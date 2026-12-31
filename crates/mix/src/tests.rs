//! Rule: tests never call the real plug-in hosts. Third-party ids are not created here
//! (create_plugin returns None under cfg(test)); a test that needs a hosted plug-in
//! adopts a fake under a clap:test.* id via MixEngine::adopt.

use super::*;
use craft_audio::AudioBuffer;
use soundcraft_model::{Insert, SourceAudio, SourceId};
use std::sync::Arc;

fn synth_session(level_db: f32) -> Session {
    use soundcraft_midi::{Note, Sequence};
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let mut seq = Sequence::default();
    seq.notes.push(Note { pitch: 60, velocity: 100, release_velocity: 64, channel: 0, start: 0, length: 960 });
    let cid = s.new_clip_id();
    let tr = s.track_mut(t).unwrap();
    tr.playlist_mut().unwrap().clips.push(Clip::midi(cid, "n", 0, 24_000, seq));
    let mut ins = Insert::new("subtractive_synth");
    ins.params.insert("level".into(), level_db);
    tr.instrument = Some(ins);
    s
}

/// A mono instrument renders in stereo and has one panner: in the middle it sounds as a stereo instrument track does, and
/// towards a side it moves there with both channels.
#[test]
fn the_pan_of_a_mono_instrument_track_places_its_sound() {
    let mut stereo = synth_session(-6.0);
    // (the synth's channels are alike, the panned ones are not)
    stereo.tracks[0].mixer.inserts[0] = Some(Insert::new("auto_pan"));
    let range = Range::new(0, 24_000);
    let level = |c: &[f32]| c.iter().map(|x| x * x).sum::<f32>().sqrt();
    let panned = |pan: f32| {
        let mut s = stereo.clone();
        s.tracks[0].format = ChannelFormat::Mono;
        s.tracks[0].mixer.pan = vec![pan];
        render_range(&s, range, 480)
    };
    let middle = render_range(&stereo, range, 480);
    assert_ne!(middle[0], middle[1]);
    assert_eq!(panned(0.0), middle);
    for (pan, side, other) in [(-1.0, 0, 1), (1.0, 1, 0)] {
        let out = panned(pan);
        assert!(level(&out[side]) > level(&middle[side]) && level(&out[other]) == 0.0, "all on one side at {pan}");
    }
}

#[test]
fn delay_line_change_keeps_buffers_and_history() {
    // #889: a latency change must not reallocate or zero the delay line in the callback.
    let mut d = DelayLine::default();
    d.set(480, 2);
    let ptrs: Vec<_> = d.bufs.iter().map(|b| b.as_ptr()).collect();
    let mut io = vec![(1..=480).map(|v| v as f32).collect::<Vec<f32>>(); 2];
    d.process(&mut io, 480);
    assert!(io.iter().all(|c| c.iter().all(|&x| x == 0.0)));
    // Shorter delay: the line keeps its storage and outputs what it already holds.
    d.set(240, 2);
    let after: Vec<_> = d.bufs.iter().map(|b| b.as_ptr()).collect();
    assert_eq!(ptrs, after, "delay line reallocated on a shorter delay");
    let mut io = vec![vec![0.0f32; 240]; 2];
    d.process(&mut io, 240);
    let want: Vec<f32> = (241..=480).map(|v| v as f32).collect();
    for c in &io {
        assert_eq!(c, &want, "held samples lost on a latency change");
    }
    // Back to the longer delay: still the same storage.
    d.set(480, 2);
    let after: Vec<_> = d.bufs.iter().map(|b| b.as_ptr()).collect();
    assert_eq!(ptrs, after, "delay line reallocated going back to its size");
}

#[test]
fn note_off_at_the_clip_end_on_a_block_boundary_releases_the_note() {
    // The note ends with its 24,000-sample clip; 480-frame blocks put that
    // note-off at the first sample of the block after the clip.
    let mut s = synth_session(-6.0);
    if let Some(ins) = s.tracks[0].instrument.as_mut() {
        ins.params.insert("amp_release".into(), 20.0);
    }
    let out = render_range(&s, Range::new(0, 48_000), 480);
    let peak = |r: std::ops::Range<usize>| out[0].get(r).unwrap_or_default().iter().fold(0.0_f32, |p, x| p.max(x.abs()));
    assert!(peak(12_000..24_000) > 0.01, "the synth should sound");
    assert!(peak(30_000..48_000) < 1e-4, "the note must be released at the clip end");
}

#[test]
fn stored_instrument_params_reach_the_plugin() {
    // #152: a saved instrument level of -12 dB must render quieter than -6 dB.
    // RMS over the held part of the note, past any parameter smoothing.
    let rms = |db: f32| {
        let out = render_range(&synth_session(db), Range::new(0, 12_000), 512);
        let tail = out[0].get(6_000..).unwrap_or_default();
        (tail.iter().map(|x| x * x).sum::<f32>() / tail.len().max(1) as f32).sqrt()
    };
    let (loud, quiet) = (rms(-6.0), rms(-12.0));
    assert!(loud > 0.0, "the synth should sound");
    assert!((quiet / loud - 0.5).abs() < 0.05, "-12 dB vs -6 dB should halve the level: {quiet} / {loud}");
}

#[test]
fn insert_slot_a_automation_does_not_drive_the_instrument() {
    let mut s = synth_session(-6.0);
    let reference = render_range(&s, Range::new(0, 12_000), 512);
    let tr = &mut s.tracks[0];
    let mut lane = soundcraft_model::AutomationLane::new(AutoParam::Plugin { slot: 0, param: "level".into() });
    lane.set_point(0, -48.0);
    tr.automation.push(lane);
    assert_eq!(render_range(&s, Range::new(0, 12_000), 512), reference);
}

fn session_with_dc(level: f32, frames: usize) -> (Session, TrackId) {
    let mut s = Session::default();
    let t = add_dc_track(&mut s, level, frames);
    (s, t)
}

fn add_dc_track(s: &mut Session, level: f32, frames: usize) -> TrackId {
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let buf = AudioBuffer { sample_rate: 48_000, channels: vec![vec![level; frames]] };
    s.pool.insert(SourceId(900), Arc::new(SourceAudio::new(buf)));
    let id = s.new_clip_id();
    if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
        pl.clips.push(Clip::audio(id, "dc", SourceId(900), 0, 0, frames as i64));
    }
    t
}

/// Per track: the solo mutes it ([`solo_mutes`]).
fn shaded(s: &Session) -> Vec<bool> {
    s.tracks.iter().map(|t| solo_mutes(s, t)).collect()
}

#[test]
fn soloing_a_vca_solos_its_members() {
    let (mut s, member) = session_with_dc(0.5, 4800);
    // Quieter than the member, so the render tells which of the two sounds.
    let other = add_dc_track(&mut s, 0.5, 4800);
    s.track_mut(other).unwrap().mixer.volume_db = -6.0;
    let vca = s.add_track(TrackKind::Vca, ChannelFormat::Mono, Some("VCA"));
    s.track_mut(member).unwrap().mixer.vca = Some(vca.0);
    s.track_mut(other).unwrap().mixer.mute = true;
    let only_member = render_range(&s, Range::new(0, 4800), 512);
    assert!(only_member[0][2000].abs() > 0.1, "the member should sound");
    s.track_mut(other).unwrap().mixer.mute = false;
    s.track_mut(vca).unwrap().mixer.solo = true;
    assert_eq!(render_range(&s, Range::new(0, 4800), 512), only_member);
    assert_eq!(shaded(&s), [false, true, false], "member, other, VCA");
    // A soloed member leaves its VCA unshaded.
    s.track_mut(vca).unwrap().mixer.solo = false;
    s.track_mut(member).unwrap().mixer.solo = true;
    assert_eq!(shaded(&s), [false, true, false], "member soloed: member, other, VCA");
}

#[test]
fn soloing_a_folder_plays_its_members() {
    let (mut s, member) = session_with_dc(0.5, 4800);
    let other = add_dc_track(&mut s, 0.5, 4800);
    s.track_mut(other).unwrap().mixer.volume_db = -6.0;
    let folder = s.add_track(TrackKind::Folder, ChannelFormat::Stereo, Some("Folder"));
    let bus = s.add_bus("Folder Bus", ChannelFormat::Stereo);
    s.track_mut(folder).unwrap().mixer.input = Route::Bus(bus);
    let m = s.track_mut(member).unwrap();
    (m.folder, m.mixer.output) = (Some(folder), Route::Bus(bus));
    s.track_mut(other).unwrap().mixer.mute = true;
    let only_member = render_range(&s, Range::new(0, 4800), 512);
    assert!(only_member[0][2000].abs() > 0.1, "the member sounds through its folder");
    s.track_mut(other).unwrap().mixer.mute = false;
    s.track_mut(folder).unwrap().mixer.solo = true;
    assert_eq!(render_range(&s, Range::new(0, 4800), 512), only_member, "the folder's solo is its member's");
    assert_eq!(shaded(&s), [false, true, false], "member, other, folder");
}

#[test]
fn soloing_an_empty_vca_mutes_nothing() {
    let (mut s, _) = session_with_dc(0.5, 4800);
    let vca = s.add_track(TrackKind::Vca, ChannelFormat::Mono, Some("VCA"));
    let all = render_range(&s, Range::new(0, 4800), 512);
    s.track_mut(vca).unwrap().mixer.solo = true;
    assert_eq!(render_range(&s, Range::new(0, 4800), 512), all);
    assert_eq!(shaded(&s), [false, false], "track, VCA");
}

/// A member of a VCA that is not soloed itself, reaching an aux through its output or through a send, next to a
/// track the solo mutes. Tracks: member, other, aux, VCA. The solo goes on the member, or on its VCA.
fn member_through_aux(by_send: bool, solo_vca: bool) -> Session {
    let (mut s, member) = session_with_dc(0.5, 4800);
    add_dc_track(&mut s, 0.5, 4800);
    let bus = s.add_bus("Verb", ChannelFormat::Stereo);
    let aux = s.add_track(TrackKind::Aux, ChannelFormat::Stereo, Some("Verb"));
    s.track_mut(aux).unwrap().mixer.input = Route::Bus(bus);
    let vca = s.add_track(TrackKind::Vca, ChannelFormat::Mono, Some("VCA"));
    let tr = s.track_mut(member).unwrap();
    tr.mixer.vca = Some(vca.0);
    if by_send {
        tr.mixer.output = Route::None;
        let mut send = soundcraft_model::SendSlot::new(Route::Bus(bus));
        send.level_db = 0.0; // a new send sits at -144 dB
        tr.mixer.sends[0] = Some(send);
    } else {
        tr.mixer.output = Route::Bus(bus);
    }
    if solo_vca {
        s.track_mut(vca).unwrap().mixer.solo = true;
    } else {
        s.track_mut(member).unwrap().mixer.solo = true;
    }
    s
}

#[test]
fn a_soloed_vcas_member_feeds_its_aux_through_the_output() {
    let (vca, own) = (member_through_aux(false, true), member_through_aux(false, false));
    let out = render_range(&vca, Range::new(0, 4800), 512);
    assert!(out[0][2000].abs() > 0.1, "the aux carries the member: {}", out[0][2000]);
    // Soloing the VCA sounds as soloing the member itself.
    assert_eq!(out, render_range(&own, Range::new(0, 4800), 512));
    assert_eq!(shaded(&vca), [false, true, false, false], "member, other, aux, VCA");
    assert_eq!(shaded(&own), shaded(&vca));
}

#[test]
fn a_soloed_vcas_member_feeds_its_send_return() {
    let (vca, own) = (member_through_aux(true, true), member_through_aux(true, false));
    let out = render_range(&vca, Range::new(0, 4800), 512);
    assert!(out[0][2000].abs() > 0.1, "the send return carries the member: {}", out[0][2000]);
    assert_eq!(out, render_range(&own, Range::new(0, 4800), 512));
    assert_eq!(shaded(&vca), [false, true, false, false], "member, other, aux, VCA");
    assert_eq!(shaded(&own), shaded(&vca));
}

#[test]
fn an_inactive_track_does_not_solo_its_aux() {
    // An inactive track plays nothing, so it is no solo source for an aux, whether soloed itself or through its VCA.
    // `other` keeps the solo on.
    for solo_vca in [false, true] {
        let mut s = member_through_aux(false, solo_vca);
        s.tracks[1].mixer.solo = true;
        s.tracks[0].inactive = true;
        assert_eq!(shaded(&s), [false, false, true, false], "solo_vca {solo_vca}: member, other, aux, VCA");
    }
}

#[test]
fn mono_center_pan_is_minus_3db() {
    let (s, _) = session_with_dc(0.5, 4800);
    let out = render_range(&s, Range::new(0, 4800), 512);
    let expect = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    assert!((out[0][1000] - expect).abs() < 1e-3, "{}", out[0][1000]);
    assert!((out[1][1000] - expect).abs() < 1e-3);
}

#[test]
fn fader_mute_and_solo() {
    let (mut s, t) = session_with_dc(0.5, 4800);
    s.track_mut(t).unwrap().mixer.volume_db = -6.0;
    let out = render_range(&s, Range::new(0, 4800), 512);
    let expect = 0.5 * std::f32::consts::FRAC_1_SQRT_2 * db_to_gain(-6.0);
    assert!((out[0][2000] - expect).abs() < 1e-3);
    s.track_mut(t).unwrap().mixer.mute = true;
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert!(out[0][2000].abs() < 1e-6);
    // Soloing another track mutes this one.
    s.track_mut(t).unwrap().mixer.mute = false;
    let other = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    s.track_mut(other).unwrap().mixer.solo = true;
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert!(out[0][2000].abs() < 1e-6);
}

#[test]
fn hard_pans() {
    let (mut s, t) = session_with_dc(0.5, 4800);
    s.track_mut(t).unwrap().mixer.pan = vec![-1.0];
    let out = render_range(&s, Range::new(0, 4800), 256);
    assert!(out[0][100] > 0.49 && out[1][100].abs() < 1e-4);
}

#[test]
fn a_stretched_clip_before_its_source_start_reads_from_the_first_sample() {
    // A clip that extends before its source (a negative offset) plays silence there. When it
    // is stretched, the read position passes through [-1, 0), which must interpolate from
    // that silence towards sample 0 of the file -- not towards sample 1.
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let buf = AudioBuffer { sample_rate: 48_000, channels: vec![vec![1.0, 0.5, 0.25, 0.125]] };
    s.pool.insert(SourceId(901), Arc::new(SourceAudio::new(buf)));
    let id = s.new_clip_id();
    let mut c = Clip::audio(id, "late", SourceId(901), -1, 0, 4);
    c.stretch = 2.0;
    if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
        pl.clips.push(c);
    }
    let out = render_clips(&s, t, Range::new(0, 4));
    // rel 0 -> source -1.0: silence; rel 1 -> source -0.5: halfway from silence to sample 0;
    // rel 2 -> source 0.0: sample 0; rel 3 -> source 0.5: halfway to sample 1.
    let want = [0.0, 0.5, 1.0, 0.75];
    for (i, w) in want.iter().enumerate() {
        assert!((out[0][i] - w).abs() < 1e-6, "frame {i}: {} vs {w}", out[0][i]);
    }
}

#[test]
fn fade_curvature_reaches_the_rendered_audio() {
    for fade_in in [true, false] {
        for curvature in [-0.5, 0.0, 0.5] {
            let (mut s, t) = session_with_dc(1.0, 8192);
            s.track_mut(t).unwrap().mixer.pan = vec![-1.0];
            let fade = soundcraft_model::Fade { len: 8192, shape: soundcraft_model::FadeShape::SCurve, curvature };
            let c = &mut s.track_mut(t).unwrap().playlist_mut().unwrap().clips[0];
            if fade_in {
                c.fade_in = fade;
            } else {
                c.fade_out = fade;
            }
            let out = render_range(&s, Range::new(0, 8192), 512);
            let expected = if curvature < 0.0 {
                0.2
            } else if curvature > 0.0 {
                0.8
            } else {
                0.5
            };
            assert!((out[0][4096] - expected).abs() < 1e-5, "{fade_in}, {curvature}: {} vs {expected}", out[0][4096]);
            assert!(out[1][4096].abs() < 1e-6);
            assert!(out[0][if fade_in { 0 } else { 8191 }].abs() < 1e-4);
        }
    }
}

#[test]
fn pan_automation_does_not_depend_on_the_block_size() {
    // Bounces render in 1024-frame blocks, playback in whatever its callback asks for (#244).
    let (mut s, t) = session_with_dc(0.5, 4800);
    {
        let l = s.track_mut(t).unwrap().lane_mut(&AutoParam::Pan(0));
        l.set_point(0, -1.0);
        l.set_point(480, 1.0);
    }
    let bounce = render_range(&s, Range::new(0, 4800), 1024);
    assert!(bounce[0][600].abs() < 1e-4 && bounce[1][600] > 0.49, "{} {}", bounce[0][600], bounce[1][600]);
    for block in [512, 100, 37] {
        assert_eq!(render_range(&s, Range::new(0, 4800), block), bounce, "block {block}");
    }
}

#[test]
fn fades_and_clip_gain_apply() {
    let (mut s, t) = session_with_dc(1.0, 48_000);
    {
        let c = &mut s.track_mut(t).unwrap().playlist_mut().unwrap().clips[0];
        c.fade_in = soundcraft_model::Fade { len: 1000, shape: soundcraft_model::FadeShape::Linear, curvature: 0.0 };
        c.gain_db = -6.0;
    }
    let out = render_range(&s, Range::new(0, 2000), 512);
    let g = std::f32::consts::FRAC_1_SQRT_2 * db_to_gain(-6.0);
    assert!(out[0][0].abs() < 1e-3);
    assert!((out[0][500] - 0.5 * g).abs() < 0.02, "{}", out[0][500]);
    assert!((out[0][1500] - g).abs() < 1e-3);
}

#[test]
fn sends_feed_aux_via_bus() {
    let (mut s, t) = session_with_dc(0.5, 4800);
    let bus = s.add_bus("Verb", ChannelFormat::Stereo);
    let aux = s.add_track(TrackKind::Aux, ChannelFormat::Stereo, Some("Verb"));
    s.track_mut(aux).unwrap().mixer.input = Route::Bus(bus);
    {
        let tr = s.track_mut(t).unwrap();
        tr.mixer.output = Route::None;
        let mut snd = soundcraft_model::SendSlot::new(Route::Bus(bus));
        snd.level_db = 0.0;
        tr.mixer.sends[0] = Some(snd);
    }
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert!(out[0][1000] > 0.1, "aux should carry the send: {}", out[0][1000]);
}

#[test]
fn send_level_automation_is_capped_at_the_fader_top() {
    // #884: a send lane point past +12 dB (pushed without `set_point`'s clamp) reads as +12.
    let (mut s, t) = session_with_dc(0.5, 4800);
    let tr = s.track_mut(t).unwrap();
    tr.lane_mut(&AutoParam::SendLevel(0)).points.push(soundcraft_model::AutomationPoint { at: 0, value: 500.0 });
    assert_eq!(send_level(s.track(t).unwrap(), 0, 0.0, 100), SEND_LEVEL_MAX_DB);
}

#[test]
fn render_bus_is_the_bus_not_the_main_mix() {
    let (mut s, t) = session_with_dc(0.5, 4800);
    let stem = s.add_bus("Stem", ChannelFormat::Stereo);
    let empty = s.add_bus("Empty", ChannelFormat::Stereo);
    s.track_mut(t).unwrap().mixer.output = Route::Bus(stem);
    let main = render_range(&s, Range::new(0, 4800), 512);
    let bus = render_bus(&s, stem, Range::new(0, 4800), 512);
    let silent = render_bus(&s, empty, Range::new(0, 4800), 512);
    assert!(main[0][1000].abs() < 1e-4, "main should not carry a track routed to the bus: {}", main[0][1000]);
    assert!(bus[0][1000].abs() > 0.1, "bus should carry the track: {}", bus[0][1000]);
    assert!(silent.iter().all(|c| c.iter().all(|x| x.abs() < 1e-6)));
}

#[test]
fn volume_automation_ramps() {
    let (mut s, t) = session_with_dc(0.5, 48_000);
    {
        let tr = s.track_mut(t).unwrap();
        let l = tr.lane_mut(&AutoParam::Volume);
        l.set_point(0, 0.0);
        l.set_point(24_000, -144.0);
    }
    let out = render_range(&s, Range::new(0, 48_000), 512);
    assert!(out[0][100] > 0.3);
    assert!(out[0][30_000].abs() < 1e-4);
}

#[test]
fn master_volume_breakpoint_does_not_ramp_the_previous_block() {
    for block in [1, 2, 37, 512, 1024] {
        let start = 37;
        let boundary = start + block as i64;
        let end = boundary + block as i64;
        let (mut s, t) = session_with_dc(0.5, end as usize);
        s.track_mut(t).unwrap().mixer.pan = vec![-1.0];
        let master = s.add_track(TrackKind::Master, ChannelFormat::Stereo, None);
        let lane = s.track_mut(master).unwrap().lane_mut(&AutoParam::Volume);
        lane.set_point(start, 0.0);
        lane.set_point(boundary - 1, 0.0);
        lane.set_point(boundary, -60.0);
        lane.set_point(end - 1, -60.0);

        let mut mixer = MixEngine::new(48_000.0, block);
        let mut out = vec![vec![0.0; block]; 2];
        for (pos, expected) in [(start, 0.5), (boundary, 0.0005)] {
            mixer.render(&s, pos, block, &mut out);
            for (i, &sample) in out[0].iter().enumerate() {
                assert!((sample - expected).abs() < 1e-6, "block {block}, position {pos}, sample {i}: {sample} vs {expected}");
            }
        }
    }
}

#[test]
fn master_volume_ramp_reaches_the_last_sample_of_the_block() {
    for block in [2, 37, 512, 1024] {
        let start = 37;
        let end = start + block as i64;
        let (mut s, t) = session_with_dc(0.5, end as usize);
        s.track_mut(t).unwrap().mixer.pan = vec![-1.0];
        let master = s.add_track(TrackKind::Master, ChannelFormat::Stereo, None);
        let lane = s.track_mut(master).unwrap().lane_mut(&AutoParam::Volume);
        lane.set_point(start, 0.0);
        lane.set_point(end - 1, -12.0);

        let out = render_range(&s, Range::new(start, end), block);
        assert_eq!(out[0].len(), block);
        assert!((out[0][0] - 0.5).abs() < 1e-6);
        let expected = 0.5 * db_to_gain(-12.0);
        assert!((out[0][block - 1] - expected).abs() < 1e-6, "block {block}: {} vs {expected}", out[0][block - 1]);
    }
}

#[test]
fn inserts_process_and_survive_unknown_plugins() {
    let (mut s, t) = session_with_dc(0.5, 4800);
    s.track_mut(t).unwrap().mixer.inserts[0] = Some(Insert::new("does-not-exist"));
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert!(out[0][100] > 0.3);
    let id = soundcraft_dsp::plugins().iter().find(|p| p.id.contains("gain")).map(|p| p.id).unwrap_or("gain");
    let mut ins = Insert::new(id);
    ins.params.insert("gain".into(), -6.0);
    s.track_mut(t).unwrap().mixer.inserts[0] = Some(ins);
    let _ = render_range(&s, Range::new(0, 4800), 512);
}

/// tangents fork: the levels along the inserts: into the chain, then out of each; a bypassed
/// insert lets out what came to it. A reader sees the loudest since it last looked.
#[test]
fn a_strip_reads_its_level_before_and_after_each_insert() {
    let (mut s, t) = session_with_dc(0.5, 9600);
    let gain = |bypass: bool| {
        let mut i = Insert::new("gain");
        i.params.insert("gain".into(), -12.0);
        i.bypass = bypass;
        Some(i)
    };
    let inserts = &mut s.track_mut(t).unwrap().mixer.inserts;
    (inserts[0], inserts[1], inserts[2]) = (gain(true), gain(false), gain(false));
    let mut eng = MixEngine::new(48_000.0, 512);
    for k in 0..8 {
        render_block(&mut eng, &s, k * 512);
    }
    let m = eng.meters.get(&t).unwrap().clone();
    let (input, out) = (m.stages.input[0], m.stages.out);
    assert!(input > 0.1, "{input}");
    assert_eq!(out[0], input, "bypassed: as it came");
    assert!(out[1] < 0.5 * input && out[2] < 0.5 * out[1], "{input} {out:?}");
    let mut held = m.clone();
    held.accumulate(&StripMeter::default());
    assert_eq!(held.stages, m.stages);
    held.reset_levels();
    assert_eq!(held.stages, Stages::default());
}

/// A built-in gain behind a third-party id, with a log of parameter sets.
struct Stateful {
    inner: Box<dyn Plugin>,
    blob: Vec<u8>,
    sets: Arc<std::sync::atomic::AtomicUsize>,
}

impl Plugin for Stateful {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.inner.prepare(sr, mb, ch);
    }
    fn reset(&mut self) {
        self.inner.reset();
    }
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.sets.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.inner.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.inner.process(io, frames);
    }
    fn state_reader(&mut self) -> Option<Box<dyn soundcraft_dsp::PluginStateReader>> {
        let blob = self.blob.clone();
        Some(Box::new(move || Some(blob.clone())))
    }
}

struct Clock {
    inner: Box<dyn Plugin>,
    seen: Arc<std::sync::Mutex<Vec<Transport>>>,
}

impl Plugin for Clock {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.inner.prepare(sr, mb, ch);
    }
    fn reset(&mut self) {
        self.inner.reset();
    }
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.inner.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.inner.process(io, frames);
    }
    fn set_transport(&mut self, t: &Transport) {
        self.seen.lock().unwrap().push(*t);
    }
}

#[test]
fn plugins_get_the_session_transport() {
    let (mut s, t) = session_with_dc(0.5, 48_000 * 4);
    s.tempo.set_tempo(0, 90.0).unwrap();
    s.tempo.set_meter(0, 3, 4).unwrap();
    s.track_mut(t).unwrap().mixer.inserts[0] = Some(Insert::new("clap:test.clock"));
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let clock = Clock { inner: soundcraft_dsp::create("gain").unwrap(), seen: Arc::clone(&seen) };
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    eng.adopt(vec![PreparedInstance { track: t, slot: 0, id: "clap:test.clock".into(), ch: 1, plugin: Box::new(clock) }]);
    render_block(&mut eng, &s, 96_000);
    eng.monitor_only = true;
    render_block(&mut eng, &s, 96_000);
    let seen = seen.lock().unwrap();
    let t0 = seen[0];
    assert!(t0.playing && !t0.recording);
    assert_eq!((t0.tempo, t0.numerator, t0.denominator, t0.samples, t0.bar), (90.0, 3, 4, 96_000, 1));
    assert!((t0.seconds - 2.0).abs() < 1e-9 && (t0.quarters - 3.0).abs() < 1e-9 && (t0.bar_start - 3.0).abs() < 1e-9);
    assert!(!seen[1].playing);
}

struct Ears {
    inner: Box<dyn Plugin>,
    heard: Arc<std::sync::Mutex<Vec<(usize, [u8; 3])>>>,
}

impl Plugin for Ears {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.inner.prepare(sr, mb, ch);
    }
    fn reset(&mut self) {
        self.inner.reset();
    }
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.inner.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.inner.process(io, frames);
    }
    fn midi(&mut self, offset: usize, msg: [u8; 3]) {
        self.heard.lock().unwrap().push((offset, msg));
    }
}

#[test]
fn notes_held_across_a_seek_are_struck_again() {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    s.track_mut(t).unwrap().instrument = Some(Insert::new("clap:test.keys"));
    let mut seq = soundcraft_midi::Sequence::default();
    // A two-note chord over the first two beats at 120 BPM (0..48_000), then a note from beat 3.
    for pitch in [60, 64] {
        seq.notes.push(soundcraft_midi::Note { pitch, velocity: 90, release_velocity: 64, channel: 0, start: 0, length: 1920 });
    }
    seq.notes.push(soundcraft_midi::Note { pitch: 67, velocity: 90, release_velocity: 64, channel: 0, start: 1920, length: 960 });
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, 96_000, seq));
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let keys = Keys { inner: soundcraft_dsp::create("gain").unwrap(), heard: Arc::clone(&heard) };
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    eng.adopt(vec![PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.keys".into(), ch: 2, plugin: Box::new(keys) }]);
    render_block(&mut eng, &s, 0);
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(60, 90), (64, 90)]);
    render_block(&mut eng, &s, 512);
    assert!(heard.lock().unwrap().is_empty(), "continuing playback does not strike held notes again");
    // Seek into the middle of the chord: both notes sound again from the block start.
    render_block(&mut eng, &s, 24_000);
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(60, 90), (64, 90)]);
    // Seek past the chord into the later note: only that one is chased.
    render_block(&mut eng, &s, 60_000);
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(67, 90)]);
}

#[test]
fn controllers_play_at_their_offsets_and_are_chased_after_a_seek() {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    s.track_mut(t).unwrap().instrument = Some(Insert::new("clap:test.ears"));
    let cc = |tick, kind, value| soundcraft_midi::CtrlEvent { tick, channel: 0, kind, value };
    let ctrls = vec![cc(4, CtrlKind::Cc(64), 127), cc(960, CtrlKind::PitchBend, -8192), cc(1920, CtrlKind::Cc(64), 0)];
    let seq = soundcraft_midi::Sequence { ctrls, ..Default::default() };
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, 48_000 * 4, seq));
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let ears = Ears { inner: soundcraft_dsp::create("gain").unwrap(), heard: Arc::clone(&heard) };
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    eng.adopt(vec![PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.ears".into(), ch: 2, plugin: Box::new(ears) }]);
    render_block(&mut eng, &s, 0);
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (100, [0xB0, 64, 127])]);
    render_block(&mut eng, &s, 36_000);
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (0, [0xB0, 64, 127]), (0, [0xE0, 0, 0])]);
    render_block(&mut eng, &s, 36_512);
    assert!(heard.lock().unwrap().is_empty());
}

struct Keys {
    inner: Box<dyn Plugin>,
    heard: Arc<std::sync::Mutex<Vec<(u8, u8)>>>,
}

impl Plugin for Keys {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.inner.prepare(sr, mb, ch);
    }
    fn reset(&mut self) {
        self.inner.reset();
    }
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.inner.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.inner.process(io, frames);
    }
    fn note_on(&mut self, _offset: usize, note: u8, velocity: u8) {
        self.heard.lock().unwrap().push((note, velocity));
    }
}

#[test]
fn real_time_properties_reach_the_instrument() {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    s.track_mut(t).unwrap().instrument = Some(Insert::new("clap:test.keys"));
    let mut seq = soundcraft_midi::Sequence::default();
    seq.notes.push(soundcraft_midi::Note { pitch: 60, velocity: 100, release_velocity: 64, channel: 0, start: 0, length: 480 });
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, 48_000, seq));
    s.edit.values.insert(format!("rtp.{}.transpose", t.0), 12.0);
    s.edit.values.insert(format!("rtp.{}.velocity", t.0), -20.0);
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let keys = Keys { inner: soundcraft_dsp::create("gain").unwrap(), heard: Arc::clone(&heard) };
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    eng.adopt(vec![PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.keys".into(), ch: 2, plugin: Box::new(keys) }]);
    render_block(&mut eng, &s, 0);
    assert_eq!(*heard.lock().unwrap(), vec![(72, 80)]);
}

#[test]
fn muted_pitches_are_not_struck_and_unmuting_brings_them_back() {
    // tangents fork: `NoteMutes`.
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    s.track_mut(t).unwrap().instrument = Some(Insert::new("clap:test.keys"));
    let mut seq = soundcraft_midi::Sequence::default();
    for (pitch, start) in [(36, 0), (38, 0), (36, 960)] {
        seq.notes.push(soundcraft_midi::Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start, length: 240 });
    }
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, 48_000 * 8, seq));
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let keys = Keys { inner: soundcraft_dsp::create("gain").unwrap(), heard: Arc::clone(&heard) };
    let mutes = Arc::new(NoteMutes::new());
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    eng.note_mutes = Some(Arc::clone(&mutes));
    eng.adopt(vec![PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.keys".into(), ch: 2, plugin: Box::new(keys) }]);
    assert!(mutes.set(t, 1u128 << 36));
    render_block(&mut eng, &s, 0);
    assert_eq!(heard.lock().unwrap().iter().map(|h| h.0).collect::<Vec<_>>(), vec![38], "the muted pitch is left out");
    // Unmuted while playing: the next kick sounds (the second beat at 120 bpm is sample 24 000).
    assert!(mutes.set(t, 0));
    let mut pos = 512;
    while pos < 30_000 {
        render_block(&mut eng, &s, pos);
        pos += 512;
    }
    assert_eq!(heard.lock().unwrap().iter().map(|h| h.0).collect::<Vec<_>>(), vec![38, 36]);
}

/// tangents fork: a pitch whose mute the matrix drives follows the matrix, not the host's own
/// mute; a hit inside the 128-sample cell the mute steps in is played as after the step.
#[test]
fn a_driven_mute_wins_over_the_hosts_own() {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    s.track_mut(t).unwrap().instrument = Some(Insert::new("clap:test.keys"));
    let mut seq = soundcraft_midi::Sequence::default();
    // A beat at 120 bpm is 24 000 samples: inside a cell (187.5 of them).
    for beat in 0..4 {
        for pitch in [36, 38] {
            seq.notes.push(soundcraft_midi::Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start: beat * 960, length: 240 });
        }
    }
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, 48_000 * 8, seq));
    // 36: struck on beats 0 and 3, muted from beat 1 to 3.
    let target = crate::ModTarget { track: t, param: crate::ModParam::RowMute(36), range: crate::ModRange::Steps { min: 0.0, max: 1.0 }, rest: None };
    let conn = crate::ModConnection {
        signal: (0..4000).map(|i| f32::from(u8::from((1000..3000).contains(&i)))).collect(),
        ratio: 1.0,
        depth: 1.0,
        gain: 1.0,
        targets: vec![crate::ModLink::full(target)],
        live: None,
        driven: None,
        scope: crate::ModScope::default(),
    };
    let table = Arc::new(crate::Modulation::new(0, 4 * 960, vec![conn]));
    assert_eq!((table.mutes_on(t), table.mutes_on(TrackId(t.0 + 1))), (1u128 << 36, 0));
    for own in [0, 1u128 << 36, 1u128 << 38] {
        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let keys = Keys { inner: soundcraft_dsp::create("gain").unwrap(), heard: Arc::clone(&heard) };
        let mutes = Arc::new(NoteMutes::new());
        mutes.set(t, own);
        let mut eng = MixEngine::new(48_000.0, 512);
        eng.set_external_instances(true);
        eng.note_mutes = Some(mutes);
        eng.modulation = Some(Arc::clone(&table));
        eng.adopt(vec![PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.keys".into(), ch: 2, plugin: Box::new(keys) }]);
        let mut struck = Vec::new();
        for block in 0..180 {
            render_block(&mut eng, &s, block * 512);
            struck.extend(heard.lock().unwrap().drain(..).filter(|h| h.0 == 36 || own == 1u128 << 38).map(|h| (h.0, block * 512 / 23_552)));
        }
        assert_eq!(struck, [(36, 0), (36, 3)], "its own mutes {own:b}");
    }
}

fn render_block(eng: &mut MixEngine, s: &Session, pos: i64) -> f32 {
    let mut out = vec![vec![0.0f32; 512]; 2];
    eng.render(s, pos, 512, &mut out);
    out[0][500]
}

/// tangents fork: a realtime host makes the built-in devices too (see `slot_specs`), so none is
/// made in the callback; one handed over again leaves the live one (and its tail) in place.
#[test]
fn a_built_in_device_the_host_made_is_the_one_that_plays() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (mut s, t) = session_with_dc(0.5, 48_000);
    let mut ins = Insert::new("gain");
    ins.params.insert("gain".into(), -6.0);
    s.track_mut(t).unwrap().mixer.inserts[0] = Some(ins);
    assert_eq!(slot_specs(&s), vec![InstanceSpec { track: t, slot: 0, id: "gain".into(), ch: 1, state: None }]);
    assert!(instance_specs(&s).is_empty(), "no hosted plugin among them");
    let made = |sets: &Arc<AtomicUsize>| {
        let mut gain = soundcraft_dsp::create("gain").unwrap();
        gain.prepare(48_000.0, 512, 1);
        PreparedInstance {
            track: t,
            slot: 0,
            id: "gain".into(),
            ch: 1,
            plugin: Box::new(Stateful { inner: gain, blob: Vec::new(), sets: Arc::clone(sets) }),
        }
    };
    let (first, second) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    eng.adopt(vec![made(&first)]);
    render_block(&mut eng, &s, 0);
    assert!(first.load(Ordering::Relaxed) > 0, "the session's parameters went to the instance handed over");
    assert!(eng.take_retired().is_empty());
    // The same device handed over once more: the live one stays, the spare is retired unused.
    eng.adopt(vec![made(&second)]);
    render_block(&mut eng, &s, 512);
    assert_eq!(second.load(Ordering::Relaxed), 0);
    assert_eq!(eng.take_retired().len(), 1);
    // A device nobody handed over is still made (an engine rendering before its host's session).
    s.track_mut(t).unwrap().mixer.inserts[1] = Some(Insert::new("gain"));
    render_block(&mut eng, &s, 1024);
    assert_eq!(eng.drain_plugins().len(), 2);
}

#[test]
fn external_instances_are_adopted_and_retired() {
    let (mut s, t) = session_with_dc(0.5, 48_000);
    let mut ins = Insert::new("clap:test.fake");
    ins.params.insert("gain".into(), -6.0);
    s.track_mut(t).unwrap().mixer.inserts[0] = Some(ins);
    let specs = instance_specs(&s);
    assert_eq!(specs, vec![InstanceSpec { track: t, slot: 0, id: "clap:test.fake".into(), ch: 1, state: None }]);
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    // Nothing to adopt yet: the slot passes audio through (and sync never tried to load a
    // CLAP plugin on this thread).
    let dry = render_block(&mut eng, &s, 0);
    assert!(dry > 0.3, "{dry}");
    let sets = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut gain = soundcraft_dsp::create("gain").unwrap();
    gain.prepare(48_000.0, 512, 1);
    let fake = Stateful { inner: gain, blob: Vec::new(), sets: Arc::clone(&sets) };
    // An instance for the wrong channel count is retired, not used.
    let wrong = Stateful { inner: soundcraft_dsp::create("gain").unwrap(), blob: Vec::new(), sets: Arc::clone(&sets) };
    eng.adopt(vec![PreparedInstance { track: t, slot: 0, id: "clap:test.fake".into(), ch: 2, plugin: Box::new(wrong) }]);
    assert!(render_block(&mut eng, &s, 512) > 0.3);
    assert_eq!(eng.take_retired().len(), 1);
    eng.adopt(vec![PreparedInstance { track: t, slot: 0, id: "clap:test.fake".into(), ch: 1, plugin: Box::new(fake) }]);
    let mut wet = 0.0;
    for b in 2..20 {
        wet = render_block(&mut eng, &s, b * 512);
    }
    assert!((wet / dry - 0.501).abs() < 0.01, "{wet} vs {dry}");
    assert!(sets.load(std::sync::atomic::Ordering::Relaxed) > 0, "no stored state: session params are pushed");
    assert!(eng.take_retired().is_empty());
    // Removing the insert retires the instance instead of dropping it here.
    s.track_mut(t).unwrap().mixer.inserts[0] = None;
    render_block(&mut eng, &s, 20 * 512);
    assert_eq!(eng.take_retired().len(), 1);
    // Instances nobody claims are retired too; drain_plugins empties the engine.
    eng.adopt(vec![PreparedInstance { track: t, slot: 3, id: "clap:x".into(), ch: 1, plugin: soundcraft_dsp::create("gain").unwrap() }]);
    render_block(&mut eng, &s, 21 * 512);
    assert_eq!(eng.take_retired().len(), 1);
    assert!(eng.drain_plugins().is_empty());
}

struct Nan(Box<dyn Plugin>);

impl Plugin for Nan {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.0.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.0.prepare(sr, mb, ch);
    }
    fn reset(&mut self) {
        self.0.reset();
    }
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.0.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.0.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        io.iter_mut().for_each(|c| c.iter_mut().take(frames).for_each(|x| *x = f32::NAN));
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
}

fn nan(track: TrackId, slot: usize, ch: usize) -> Vec<PreparedInstance> {
    vec![PreparedInstance { track, slot, id: "clap:test.nan".into(), ch, plugin: Box::new(Nan(soundcraft_dsp::create("gain").unwrap())) }]
}

#[test]
fn an_insert_that_puts_out_nan_is_taken_out_until_the_next_reset() {
    let (mut s, a) = session_with_dc(0.5, 48_000);
    let b = add_dc_track(&mut s, 0.5, 48_000);
    s.track_mut(a).unwrap().mixer.inserts[2] = Some(Insert::new("clap:test.nan"));
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    let both = render_block(&mut eng, &s, 0);
    eng.adopt(nan(a, 2, 1));
    let only_b = render_block(&mut eng, &s, 512);
    assert!(only_b > 0.3 && (only_b - both / 2.0).abs() < 1e-6, "{only_b} vs {both}");
    assert_eq!(eng.meters[&a].plugin_failures, PluginFailures { count: 1, last: 2 });
    assert_eq!(eng.meters[&b].plugin_failures, PluginFailures::default());
    assert_eq!(render_block(&mut eng, &s, 1024), both);
    eng.reset();
    assert_eq!(render_block(&mut eng, &s, 1536), only_b);
    assert_eq!(eng.meters[&a].plugin_failures.count, 2);
}

/// A plugin that fails again after its one reset retry stays failed for the session, instead of
/// oscillating the track's latency (and its delay-line reallocations) on every stop/seek (#919).
#[test]
fn a_repeatedly_failing_insert_gets_only_one_reset_retry() {
    let (mut s, a) = session_with_dc(0.5, 48_000);
    let _b = add_dc_track(&mut s, 0.5, 48_000);
    s.track_mut(a).unwrap().mixer.inserts[2] = Some(Insert::new("clap:test.nan"));
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    let both = render_block(&mut eng, &s, 0);
    eng.adopt(nan(a, 2, 1));
    let only_b = render_block(&mut eng, &s, 512);
    assert!((only_b - both / 2.0).abs() < 1e-6, "{only_b} vs {both}");
    // While failed it passes the track's audio through, dry.
    assert_eq!(render_block(&mut eng, &s, 1024), both);
    // The first reset grants the single retry; it fails again.
    eng.reset();
    assert_eq!(render_block(&mut eng, &s, 1536), only_b);
    assert_eq!(eng.meters[&a].plugin_failures.count, 2);
    // A later reset does not retry it again: the block stays dry and the count does not move.
    eng.reset();
    assert_eq!(render_block(&mut eng, &s, 2048), both);
    assert_eq!(eng.meters[&a].plugin_failures.count, 2);
}

#[test]
fn nan_from_an_instrument_or_a_master_insert_is_contained() {
    let mut s = synth_session(-6.0);
    let synth = s.tracks[0].id;
    s.track_mut(synth).unwrap().instrument = Some(Insert::new("clap:test.nan"));
    let b = add_dc_track(&mut s, 0.5, 48_000);
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    eng.adopt(nan(synth, INSTRUMENT_SLOT, 2));
    let only_b = render_block(&mut eng, &s, 0);
    assert!(only_b > 0.3, "{only_b}");
    assert_eq!(eng.meters[&synth].plugin_failures, PluginFailures { count: 1, last: INSTRUMENT_SLOT });
    assert_eq!(eng.meters[&b].plugin_failures, PluginFailures::default());
    let m = s.add_track(TrackKind::Master, ChannelFormat::Stereo, None);
    s.track_mut(m).unwrap().mixer.inserts[0] = Some(Insert::new("clap:test.nan"));
    eng.adopt(nan(m, 0, 2));
    assert_eq!(render_block(&mut eng, &s, 512), 0.0);
    assert_eq!(eng.meters[&m].plugin_failures, PluginFailures { count: 1, last: 0 });
    assert_eq!(render_block(&mut eng, &s, 1024), only_b);
}

#[test]
fn failed_inserts_stop_contributing_latency_until_reset() {
    for kind in [TrackKind::Audio, TrackKind::Aux, TrackKind::Folder, TrackKind::Master] {
        for block in [64, 512] {
            let mut s = Session::default();
            s.edit.delay_compensation = true;
            let source = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
            let mut impulse = vec![0.0; block * 6];
            for at in [block, block * 2, block * 4] {
                impulse[at] = 0.25;
            }
            s.pool.insert(SourceId(900), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![impulse.clone(), impulse] })));
            let cid = s.new_clip_id();
            s.track_mut(source).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(cid, "impulses", SourceId(900), 0, 0, (block * 6) as i64));
            let target = if kind == TrackKind::Audio { source } else { s.add_track(kind, ChannelFormat::Stereo, None) };
            if matches!(kind, TrackKind::Aux | TrackKind::Folder) {
                let bus = s.add_bus("Return", ChannelFormat::Stereo);
                s.track_mut(source).unwrap().mixer.output = Route::Bus(bus);
                s.track_mut(target).unwrap().mixer.input = Route::Bus(bus);
            }
            let mut failed = Insert::new("clap:test.nan");
            failed.params.insert("lookahead".into(), 5.0);
            let mut healthy = Insert::new("compressor");
            healthy.params.insert("lookahead".into(), 1.0);
            healthy.params.insert("ratio".into(), 1.0);
            let tr = s.track_mut(target).unwrap();
            tr.mixer.inserts[0] = Some(failed);
            tr.mixer.inserts[1] = Some(healthy);
            let mut plugin = soundcraft_dsp::create("compressor").unwrap();
            plugin.prepare(48_000.0, block, 2);
            let mut eng = MixEngine::new(48_000.0, block);
            eng.set_external_instances(true);
            eng.adopt(vec![PreparedInstance { track: target, slot: 0, id: "clap:test.nan".into(), ch: 2, plugin: Box::new(Nan(plugin)) }]);
            let mut out = vec![vec![0.0; block]; 2];
            eng.render(&s, 0, block, &mut out);
            assert!(out.iter().flatten().all(|x| *x == 0.0));
            assert_eq!(eng.meters[&target].plugin_failures.count, 1);

            for b in [1, 2, 4] {
                if b == 4 {
                    // Reset retries the failed plugin once; the next block must drop its
                    // latency again, while keeping the healthy insert's 48-sample delay.
                    eng.reset();
                    eng.render(&s, (block * 3) as i64, block, &mut out);
                    assert_eq!(eng.meters[&target].plugin_failures.count, 2);
                }
                eng.render(&s, (block * b) as i64, block, &mut out);
                assert_eq!(eng.latency, 48, "{kind:?}, block {block}, pass {b}: only the healthy insert delays audio");
                for channel in &out {
                    assert_eq!(impulse_at(channel), vec![48], "{kind:?}, block {block}, pass {b}: no compensation for the failed insert");
                    assert!((channel[48] - 0.25).abs() < 1e-5);
                }
            }
        }
    }
}

#[test]
fn a_new_instance_replaces_a_matching_one_in_its_slot() {
    // The host removed and re-added the plugin, and both session updates reached the audio
    // thread in one go: the slot still holds the old instance (same id, same channels), but
    // the host made a new one and drives its editor. The new one must win, or the editor
    // talks to an instance that was retired ("the plugin is gone").
    let (mut s, t) = session_with_dc(0.5, 48_000);
    s.track_mut(t).unwrap().mixer.inserts[0] = Some(Insert::new("clap:test.fake"));
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    let sets = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let make = |blob: &[u8]| {
        let mut gain = soundcraft_dsp::create("gain").unwrap();
        gain.prepare(48_000.0, 512, 1);
        Box::new(Stateful { inner: gain, blob: blob.to_vec(), sets: Arc::clone(&sets) })
    };
    eng.adopt(vec![PreparedInstance { track: t, slot: 0, id: "clap:test.fake".into(), ch: 1, plugin: make(b"old") }]);
    render_block(&mut eng, &s, 0);
    assert!(eng.take_retired().is_empty());
    eng.adopt(vec![PreparedInstance { track: t, slot: 0, id: "clap:test.fake".into(), ch: 1, plugin: make(b"new") }]);
    render_block(&mut eng, &s, 512);
    let mut retired = eng.take_retired();
    assert_eq!(retired.len(), 1, "the old instance is retired");
    assert_eq!(retired[0].save_state(), Some(b"old".to_vec()), "the new instance stays");
}

#[test]
fn stored_state_comes_first_then_session_params() {
    let (mut s, t) = session_with_dc(0.5, 48_000);
    let mut ins = Insert::new("vst3:00000000000000000000000000000001");
    ins.params.insert("gain".into(), -6.0);
    ins.set_state_bytes(b"stored");
    s.track_mut(t).unwrap().mixer.inserts[0] = Some(ins);
    assert_eq!(instance_specs(&s)[0].state.as_deref(), Some(&b"stored"[..]));
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    let sets = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let fake = Stateful { inner: soundcraft_dsp::create("gain").unwrap(), blob: Vec::new(), sets: Arc::clone(&sets) };
    eng.adopt(vec![PreparedInstance { track: t, slot: 0, id: "vst3:00000000000000000000000000000001".into(), ch: 1, plugin: Box::new(fake) }]);
    render_block(&mut eng, &s, 0);
    assert_eq!(sets.load(std::sync::atomic::Ordering::Relaxed), 1, "session params apply once");
    render_block(&mut eng, &s, 512);
    assert_eq!(sets.load(std::sync::atomic::Ordering::Relaxed), 1);
    s.track_mut(t).unwrap().mixer.inserts[0].as_mut().unwrap().params.insert("gain".into(), -12.0);
    render_block(&mut eng, &s, 1024);
    assert_eq!(sets.load(std::sync::atomic::Ordering::Relaxed), 2, "later session edits apply");
    // Offline (not external): third-party plugins are simply absent (tests never load real ones).
    let out = render_range(&s, Range::new(0, 1024), 512);
    assert!(out[0][100] > 0.3);
}

#[test]
fn clip_effects_gain_and_trim_automation_apply() {
    let (mut s, t) = session_with_dc(0.5, 4800);
    let cid = s.track(t).unwrap().clips()[0].id.0;
    s.edit.values.insert(format!("clip_fx.{cid}.gain"), -6.0);
    let out = render_range(&s, Range::new(0, 4800), 512);
    let expect = 0.5 * std::f32::consts::FRAC_1_SQRT_2 * db_to_gain(-6.0);
    assert!((out[0][2000] - expect).abs() < 0.01, "{}", out[0][2000]);
    s.edit.set_flag(&format!("clip_fx.bypass.{cid}"), true);
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert!((out[0][2000] - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01);
    s.track_mut(t).unwrap().lane_mut(&AutoParam::Plugin { slot: u8::MAX, param: "trim".into() }).set_point(0, -12.0);
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert!(out[0][2000] < 0.2, "{}", out[0][2000]);
}

#[test]
fn delay_compensation_aligns_latent_tracks() {
    let mut s = Session::default();
    let mut imp = vec![0.0f32; 48_000];
    imp[1000] = 1.0;
    s.pool.insert(SourceId(900), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![imp] })));
    let mut ids = Vec::new();
    for (pan, fx) in [(-1.0f32, true), (1.0, false)] {
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
        let cid = s.new_clip_id();
        let tr = s.track_mut(t).unwrap();
        tr.playlist_mut().unwrap().clips.push(Clip::audio(cid, "i", SourceId(900), 0, 0, 48_000));
        tr.mixer.pan = vec![pan];
        if fx {
            tr.mixer.inserts[0] = Some(Insert::new("maximizer"));
        }
        ids.push(t);
    }
    let argmax = |c: &[f32]| c.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).map(|(i, _)| i).unwrap();
    let lat = soundcraft_dsp::create("maximizer").unwrap().latency();
    assert!(lat > 0, "test needs a latent plugin");
    let out = render_range(&s, Range::new(0, 8000), 512);
    assert_eq!(argmax(&out[0]), argmax(&out[1]), "PDC should align L and R");
    s.edit.delay_compensation = false;
    let out = render_range(&s, Range::new(0, 8000), 512);
    assert_ne!(argmax(&out[0]), argmax(&out[1]));
}

/// A reset (stop, locate) must not leave the previous position's audio in the alignment delay.
#[test]
fn reset_clears_delay_compensation_history() {
    let (mut s, t) = session_with_dc(0.5, 4800);
    s.edit.click = false;
    s.track_mut(t).unwrap().mixer.pan = vec![1.0];
    let latent = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let mut comp = Insert::new("compressor");
    comp.params.insert("lookahead".into(), 5.0);
    s.track_mut(latent).unwrap().mixer.inserts[0] = Some(comp);
    let mut eng = MixEngine::new(48_000.0, 512);
    let mut out = vec![vec![0.0f32; 512]; 2];
    for b in 0..9 {
        eng.render(&s, b * 512, 512, &mut out);
    }
    assert!(eng.latency > 0 && out[1][500] > 0.3, "the fixture plays through the alignment delay");
    eng.reset();
    eng.render(&s, 1_000_000, 512, &mut out);
    assert!(out.iter().flatten().all(|x| *x == 0.0), "old aligned audio after a reset");
}

/// A reset (stop, locate) must clear the cached clip EQ/compressor history too.
#[test]
fn reset_clears_clip_effect_history() {
    // Compressor lookahead delay, then EQ high-pass filter state, each primed with DC.
    for (param, value) in [("comp.lookahead", 5.0), ("eq.hpf_on", 1.0)] {
        let (mut s, t) = session_with_dc(0.5, 9600);
        s.edit.click = false;
        let cid = s.track(t).unwrap().clips()[0].id.0;
        s.edit.values.insert(format!("clip_fx.{cid}.{param}"), value);
        let mut out = vec![vec![0.0f32; 512]; 2];
        let mut eng = MixEngine::new(48_000.0, 512);
        for b in 0..4 {
            eng.render(&s, b * 512, 512, &mut out);
        }
        eng.reset();
        eng.render(&s, 4096, 512, &mut out);
        let mut fresh = MixEngine::new(48_000.0, 512);
        let mut expect = vec![vec![0.0f32; 512]; 2];
        fresh.render(&s, 4096, 512, &mut expect);
        assert_eq!(out, expect, "{param}: clip effect state survived the reset");
    }
}

fn impulse_at(ch: &[f32]) -> Vec<usize> {
    ch.iter().enumerate().filter(|(_, v)| v.abs() > 1e-4).map(|(i, _)| i).collect()
}

/// An aux insert's lookahead is part of the mix latency on the first block, not the block after.
#[test]
fn delay_compensation_aligns_an_aux_insert() {
    let mut s = Session::default();
    let n = 8192;
    let mut left = vec![0.0f32; n];
    for at in [0usize, 2048, 8000] {
        left[at] = 0.25;
    }
    s.pool.insert(SourceId(901), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![left.clone(), left] })));
    let bus = s.add_bus("Test Bus", ChannelFormat::Stereo);
    let source = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, Some("Source"));
    let aux = s.add_track(TrackKind::Aux, ChannelFormat::Stereo, Some("Return"));
    let cid = s.new_clip_id();
    s.track_mut(source).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(cid, "impulses", SourceId(901), 0, 0, n as i64));
    s.track_mut(source).unwrap().mixer.output = Route::Bus(bus);
    s.track_mut(aux).unwrap().mixer.input = Route::Bus(bus);
    let render = |s: &Session, start: i64, end: i64| render_range(s, Range::new(start, end), 1024);
    let control = render(&s, 0, n as i64);
    assert_eq!(impulse_at(&control[0]), vec![0, 2048, 8000]);
    assert_eq!(impulse_at(&control[1]), impulse_at(&control[0]));

    let mut comp = Insert::new("compressor");
    comp.params.insert("lookahead".into(), 5.0);
    comp.params.insert("ratio".into(), 1.0);
    s.track_mut(source).unwrap().mixer.inserts[0] = Some(comp.clone());
    let on_source = render(&s, 0, n as i64);
    assert_eq!(impulse_at(&on_source[0]), impulse_at(&control[0]));

    s.track_mut(source).unwrap().mixer.inserts[0] = None;
    s.track_mut(aux).unwrap().mixer.inserts[0] = Some(comp);
    let on_aux = render(&s, 0, n as i64);
    assert_eq!(impulse_at(&on_aux[0]), vec![0, 2048, 8000], "aux lookahead must stay inside the bounce");
    assert_eq!(impulse_at(&on_aux[1]), impulse_at(&on_aux[0]));
    assert!((on_aux[0][8000] - 0.25).abs() < 1e-3, "{}", on_aux[0][8000]);
    let partial = render(&s, 2048, 3072);
    assert_eq!(impulse_at(&partial[0]), vec![0]);

    s.track_mut(aux).unwrap().mixer.inserts[0].as_mut().unwrap().params.insert("lookahead".into(), 0.0);
    let zero = render(&s, 0, n as i64);
    assert_eq!(impulse_at(&zero[0]), impulse_at(&control[0]));
}

#[test]
fn offline_renders_line_up_with_the_timeline_in_any_block_size() {
    let mut s = Session::default();
    let mut imp = vec![0.0f32; 48_000];
    imp[1000] = 1.0;
    s.pool.insert(SourceId(900), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![imp] })));
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let bus = s.add_bus("Stem", ChannelFormat::Stereo);
    let cid = s.new_clip_id();
    let tr = s.track_mut(t).unwrap();
    tr.playlist_mut().unwrap().clips.push(Clip::audio(cid, "i", SourceId(900), 0, 0, 48_000));
    tr.mixer.inserts[0] = Some(Insert::new("maximizer"));
    let mut send = soundcraft_model::SendSlot::new(Route::Bus(bus));
    send.level_db = 0.0;
    tr.mixer.sends[0] = Some(send);
    let latency = soundcraft_dsp::create("maximizer").unwrap().latency();
    assert!(latency > 16);
    for source in [None, Some(bus)] {
        for block in [16, 100, 512] {
            let mut got = Vec::new();
            let mut skipped = 0;
            let mut render = RangeRender::new(&s, source, Range::new(900, 2900), block);
            while let Some((chunk, n)) = render.next_block(&s) {
                assert!(n <= block);
                skipped += usize::from(n == 0);
                got.extend_from_slice(&chunk[0][..n]);
            }
            assert_eq!(got.len(), 2000, "{source:?} block {block}");
            assert_eq!(skipped, latency / block, "{source:?} block {block}");
            let peak = got.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).map(|(i, _)| i);
            assert_eq!(peak, Some(100), "{source:?} block {block}");
        }
    }
}

#[test]
fn a_plugins_bogus_latency_is_capped() {
    struct Latent(Box<dyn Plugin>);
    impl Plugin for Latent {
        fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
            self.0.info()
        }
        fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
            self.0.prepare(sr, mb, ch);
        }
        fn reset(&mut self) {
            self.0.reset();
        }
        fn set_param(&mut self, id: &str, v: f32) -> bool {
            self.0.set_param(id, v)
        }
        fn param(&self, id: &str) -> Option<f32> {
            self.0.param(id)
        }
        fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
            self.0.process(io, frames);
        }
        fn latency(&self) -> usize {
            u32::MAX as usize
        }
    }
    let (mut s, t) = session_with_dc(0.5, 48_000);
    let aux = s.add_track(TrackKind::Aux, ChannelFormat::Mono, None);
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    for track in [t, aux] {
        s.track_mut(track).unwrap().mixer.inserts[0] = Some(Insert::new("clap:test.latent"));
        let mut gain = soundcraft_dsp::create("gain").unwrap();
        gain.prepare(48_000.0, 512, 1);
        eng.adopt(vec![PreparedInstance { track, slot: 0, id: "clap:test.latent".into(), ch: 1, plugin: Box::new(Latent(gain)) }]);
    }
    render_block(&mut eng, &s, 0);
    assert_eq!((eng.track_latency, eng.latency), (MAX_LATENCY, 2 * MAX_LATENCY));
}

#[test]
fn a_hosted_instruments_latency_is_compensated() {
    // #1474: a synth that reports latency plays late. Its delay must count toward the mix
    // latency and align, the way an insert's does.
    struct LatentSynth {
        inner: Box<dyn Plugin>,
        n: usize,
        t: usize,
        pending: Option<usize>,
    }
    impl Plugin for LatentSynth {
        fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
            self.inner.info()
        }
        fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
            self.inner.prepare(sr, mb, ch);
        }
        fn reset(&mut self) {
            self.inner.reset();
        }
        fn set_param(&mut self, id: &str, v: f32) -> bool {
            self.inner.set_param(id, v)
        }
        fn param(&self, id: &str) -> Option<f32> {
            self.inner.param(id)
        }
        fn note_on(&mut self, offset: usize, _: u8, _: u8) {
            self.pending = Some(self.t + offset + self.n);
        }
        fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
            for c in io.iter_mut() {
                for (i, x) in c.iter_mut().take(frames).enumerate() {
                    *x = if Some(self.t + i) == self.pending { 0.25 } else { 0.0 };
                }
            }
            self.t += frames;
        }
        fn latency(&self) -> usize {
            self.n
        }
    }
    use soundcraft_midi::{Note, Sequence};
    let n = 500;
    let mut s = Session::default();
    s.edit.delay_compensation = true;
    let audio = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
    let mut click = vec![0.0f32; 48_000];
    click[24_000] = 0.25;
    s.pool.insert(SourceId(1474), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![click.clone(), click] })));
    let cid = s.new_clip_id();
    s.track_mut(audio).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(cid, "click", SourceId(1474), 0, 0, 48_000));
    let inst = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let mut seq = Sequence::default();
    seq.notes.push(Note { pitch: 60, velocity: 100, release_velocity: 64, channel: 0, start: 960, length: 240 });
    let mcid = s.new_clip_id();
    s.track_mut(inst).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(mcid, "note", 0, 48_000, seq));
    s.track_mut(inst).unwrap().instrument = Some(Insert::new("clap:test.latent"));
    let mut eng = MixEngine::new(48_000.0, 1024);
    eng.set_external_instances(true);
    eng.adopt(vec![PreparedInstance {
        track: inst,
        slot: INSTRUMENT_SLOT,
        id: "clap:test.latent".into(),
        ch: 2,
        plugin: Box::new(LatentSynth { inner: soundcraft_dsp::create("gain").unwrap(), n, t: 0, pending: None }),
    }]);
    let mut out = vec![vec![0.0; 1024]; 2];
    let mut rendered = Vec::new();
    for b in 0..48 {
        eng.render(&s, b * 1024, 1024, &mut out);
        rendered.extend_from_slice(&out[0]);
    }
    assert_eq!(eng.latency, n, "the hosted instrument's latency is part of the mix latency");
    let impulses: Vec<_> = rendered.iter().enumerate().filter(|(_, v)| v.abs() > 1e-6).map(|(i, _)| i).collect();
    assert_eq!(impulses, vec![24_000 + n], "both the audio click and instrument impulse align");
    assert!((rendered[24_000 + n] - 0.5).abs() < 1e-6, "the aligned impulses add, neither is missing");
}

#[test]
fn input_monitoring_replaces_clips() {
    let (mut s, t) = session_with_dc(0.5, 4800);
    s.track_mut(t).unwrap().mixer.input = Route::Hardware("In 1".into());
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.input = vec![vec![0.25; 512]];
    let mut out = vec![vec![0.0; 512]; 2];
    // Not monitored: the clip plays.
    eng.render(&s, 0, 512, &mut out);
    assert!((out[0][100] - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
    // Monitored: the input replaces it, and it still sounds when stopped.
    s.track_mut(t).unwrap().mixer.input_monitor = true;
    eng.render(&s, 512, 512, &mut out);
    assert!((out[0][100] - 0.25 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3, "{}", out[0][100]);
    eng.monitor_only = true;
    eng.render(&s, 1024, 512, &mut out);
    assert!(out[0][100] > 0.1);
    s.track_mut(t).unwrap().mixer.input_monitor = false;
    eng.render(&s, 1024, 512, &mut out);
    assert!(out[0][100].abs() < 1e-6, "stopped, unmonitored: silence");
}

/// A track whose input is "no input" (`Route::None`) hears nothing, not hardware input 1.
#[test]
fn a_track_with_no_input_monitors_nothing() {
    let (mut s, t) = session_with_dc(0.0, 4800);
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.input = vec![vec![0.25; 512], vec![0.5; 512]];
    eng.monitor_only = true;
    let mut out = vec![vec![0.0; 512]; 2];
    s.track_mut(t).unwrap().mixer.input_monitor = true;
    s.track_mut(t).unwrap().mixer.input = Route::None;
    eng.render(&s, 0, 512, &mut out);
    assert!(out.iter().all(|c| c.iter().all(|x| *x == 0.0)), "no input: silence, not In 1");
    s.track_mut(t).unwrap().mixer.input = Route::Hardware("In 2".into());
    eng.render(&s, 512, 512, &mut out);
    assert!((out[0][100] - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3, "In 2 is heard: {}", out[0][100]);
}

#[test]
fn empty_session_is_silent() {
    let s = Session::default();
    let out = render_range(&s, Range::new(0, 1000), 128);
    assert!(out.iter().all(|c| c.iter().all(|x| *x == 0.0)));
}

#[test]
fn strip_workspace_keeps_its_allocation_between_blocks() {
    let mut s = Session::default();
    for _ in 0..6 {
        s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    }
    let mut eng = MixEngine::new(48_000.0, 512);
    let mut out = vec![vec![0.0; 512]; 2];
    eng.render(&s, 0, 512, &mut out);
    let capacity = eng.work.capacity();
    assert!(capacity >= 6);
    eng.render(&s, 512, 512, &mut out);
    assert_eq!(eng.work.capacity(), capacity);
}

#[test]
fn stopped_monitoring_does_not_click() {
    let mut s = Session::default();
    s.edit.click = true;
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.metronome = true;
    eng.monitor_only = true;
    let mut out = vec![vec![0.0f32; 512]; 2];
    for _ in 0..4 {
        eng.render(&s, 0, 512, &mut out);
        assert!(out.iter().all(|c| c.iter().all(|x| *x == 0.0)));
    }
}

/// Renders `len` frames from zero the way playback does (metronome on), in blocks of `block`.
fn render_playback(s: &Session, len: usize, block: usize, recording: bool) -> Vec<Vec<f32>> {
    let mut eng = MixEngine::new(s.sample_rate.as_f64() as f32, block);
    eng.metronome = true;
    eng.recording = recording;
    let mut out = vec![vec![0.0f32; len]; 2];
    let mut tmp = vec![vec![0.0f32; block]; 2];
    let mut done = 0usize;
    while done < len {
        let n = (len - done).min(block);
        eng.render(s, done as i64, n, &mut tmp);
        for (o, t) in out.iter_mut().zip(tmp.iter()) {
            if let (Some(d), Some(src)) = (o.get_mut(done..done + n), t.get(..n)) {
                d.copy_from_slice(src);
            }
        }
        done += n;
    }
    out
}

#[test]
fn click_sounds_on_every_beat_only_in_playback() {
    let mut s = Session::default();
    let beat = s.sample_rate.as_f64() as usize * 60 / 120; // 120 BPM quarter notes
    let len = beat * 8;
    s.edit.click = true;
    // Offline renders (bounces, stems) never print the metronome.
    let offline = render_range(&s, Range::new(0, len as i64), 512);
    assert!(offline.iter().all(|c| c.iter().all(|x| *x == 0.0)));

    let out = render_playback(&s, len, 512, false);
    for b in 0..8usize {
        let at = b * beat;
        let on: f32 = out[0][at..at + 200].iter().map(|x| x.abs()).fold(0.0, f32::max);
        let off: f32 = out[0][at + beat / 2..at + beat / 2 + 200].iter().map(|x| x.abs()).fold(0.0, f32::max);
        assert!(on > 0.1, "beat {b} should click, peak {on}");
        assert_eq!(off, 0.0, "between beats must stay silent");
        assert_eq!(out[0][at], out[1][at], "both channels get the click");
    }
    // Blocks that start mid-beat render the same clicks as a single pass.
    let split = render_playback(&s, len, 97, false);
    assert_eq!(out, split);
}

#[test]
fn click_only_during_record_follows_recording() {
    let mut s = Session::default();
    s.edit.click = true;
    s.edit.set_flag("click.only_during_record", true);
    let idle = render_playback(&s, 48_000, 512, false);
    assert!(idle.iter().all(|c| c.iter().all(|x| *x == 0.0)));
    let rec = render_playback(&s, 48_000, 512, true);
    assert!(rec.iter().any(|c| c.iter().any(|x| x.abs() > 0.1)));
}

/// A session with one track of `fmt` playing a distinct DC level per channel (0.1, 0.2, …).
fn multichannel_session(fmt: ChannelFormat, main: ChannelFormat, frames: usize) -> (Session, TrackId) {
    let mut s = Session::default();
    s.outputs[0].format = main;
    let t = s.add_track(TrackKind::Audio, fmt, None);
    let chans: Vec<Vec<f32>> = (0..fmt.channels()).map(|c| (0..frames).map(|i| 0.1 * (c + 1) as f32 + (i % 7) as f32 * 1e-3).collect()).collect();
    s.pool.insert(SourceId(901), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: chans })));
    let id = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(id, "mc", SourceId(901), 0, 0, frames as i64));
    (s, t)
}

#[test]
fn surround_track_passes_through_bit_exact() {
    let (s, _) = multichannel_session(ChannelFormat::Surround51, ChannelFormat::Surround51, 4800);
    let src = s.pool.get(SourceId(901)).unwrap().buffer.channels.clone();
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert_eq!(out.len(), 6);
    for (o, x) in out.iter().zip(src.iter()) {
        assert_eq!(o, x, "5.1 → 5.1 must be bit-exact");
    }
}

#[test]
fn surround_to_stereo_folds_down_itu() {
    let (s, _) = multichannel_session(ChannelFormat::Surround51, ChannelFormat::Stereo, 4800);
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert_eq!(out.len(), 2);
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let x = |c: usize| 0.1 * (c + 1) as f32 + (1000 % 7) as f32 * 1e-3;
    // L R C LFE Ls Rs.
    let l = x(0) + h * x(2) + h * x(4);
    let r = x(1) + h * x(2) + h * x(5);
    assert!((out[0][1000] - l).abs() < 1e-5, "{} vs {l}", out[0][1000]);
    assert!((out[1][1000] - r).abs() < 1e-5, "{} vs {r}", out[1][1000]);
}

#[test]
fn mono_track_on_surround_main_pans() {
    let (mut s, t) = session_with_dc(0.5, 4800);
    s.outputs[0].format = ChannelFormat::Surround51;
    // No surround pan: stereo behaviour on L/R.
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert_eq!(out.len(), 6);
    let h = 0.5 * gains(0.0, PanLaw::Minus3).0;
    assert!((out[0][100] - h).abs() < 1e-6 && (out[1][100] - h).abs() < 1e-6);
    assert!(out[2..].iter().all(|c| c[100].abs() < 1e-7));
    // Front centre: the centre speaker only.
    s.track_mut(t).unwrap().mixer.surround = Some(SurroundPan::default());
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert!((out[2][100] - 0.5).abs() < 1e-4, "{}", out[2][100]);
    assert!(out.iter().enumerate().all(|(c, x)| c == 2 || x[100].abs() < 1e-4));
    // Rear right with LFE: Rs plus the LFE send.
    s.track_mut(t).unwrap().mixer.surround = Some(SurroundPan { x: 1.0, y: -1.0, lfe_db: -6.0, ..SurroundPan::default() });
    let mut eng = MixEngine::new(48_000.0, 512);
    let mut buf = vec![vec![0.0; 512]; 6];
    eng.render(&s, 0, 512, &mut buf);
    assert!((buf[5][100] - 0.5).abs() < 1e-4 && (buf[3][100] - 0.5 * db_to_gain(-6.0)).abs() < 1e-4);
    assert_eq!(eng.main_meter.peaks.len(), 6);
    assert_eq!(eng.meters.get(&t).map(|m| m.peaks.len()), Some(1));
    // A stereo device buffer gets the first two channels.
    let mut two = vec![vec![1.0; 512]; 2];
    eng.render(&s, 512, 512, &mut two);
    assert!(two[0][10].abs() < 1e-6);
}

#[test]
fn surround_busses_and_master_fader() {
    let (mut s, t) = multichannel_session(ChannelFormat::Surround51, ChannelFormat::Surround51, 4800);
    let bus = s.add_bus("Stem", ChannelFormat::Surround51);
    let aux = s.add_track(TrackKind::Aux, ChannelFormat::Surround51, Some("Stem"));
    s.track_mut(aux).unwrap().mixer.input = Route::Bus(bus);
    s.track_mut(t).unwrap().mixer.output = Route::Bus(bus);
    let m = s.add_track(TrackKind::Master, ChannelFormat::Surround51, None);
    s.track_mut(m).unwrap().mixer.volume_db = -6.0;
    let out = render_range(&s, Range::new(0, 4800), 512);
    let g = db_to_gain(-6.0);
    for (c, ch) in out.iter().enumerate() {
        let x = 0.1 * (c + 1) as f32 + (1000 % 7) as f32 * 1e-3;
        assert!((ch[1000] - x * g).abs() < 1e-5, "channel {c}: {} vs {}", ch[1000], x * g);
    }
    // A mono bus sums a stereo source like the old stereo bus did.
    let (mut s, t) = session_with_dc(0.5, 4800);
    let bus = s.add_bus("Mono", ChannelFormat::Mono);
    let aux = s.add_track(TrackKind::Aux, ChannelFormat::Mono, Some("M"));
    s.track_mut(aux).unwrap().mixer.input = Route::Bus(bus);
    s.track_mut(aux).unwrap().mixer.pan = vec![-1.0];
    s.track_mut(t).unwrap().mixer.output = Route::Bus(bus);
    let out = render_range(&s, Range::new(0, 4800), 512);
    assert!((out[0][1000] - 0.5 * gains(0.0, PanLaw::Minus3).0).abs() < 1e-6, "{}", out[0][1000]);
}

#[test]
fn surround_upmix_and_downmix_between_layouts() {
    // 5.1 → 7.1: shared speakers map 1:1; 5.x surrounds pan between the 7.1 sides and rears.
    let (s, _) = multichannel_session(ChannelFormat::Surround51, ChannelFormat::Surround71, 2000);
    let out = render_range(&s, Range::new(0, 2000), 512);
    assert_eq!(out.len(), 8);
    let x = |c: usize| 0.1 * (c + 1) as f32 + (100 % 7) as f32 * 1e-3;
    for (c, ch) in out.iter().enumerate().take(4) {
        assert!((ch[100] - x(c)).abs() < 1e-6);
    }
    let e_ls = out[4][100].powi(2) + out[6][100].powi(2);
    assert!((e_ls - x(4).powi(2)).abs() < 1e-5, "Ls energy is preserved");
}

#[test]
fn apply_matrix_span_matches_the_plain_per_sample_sum() {
    let src: Vec<Vec<f32>> = (0..3).map(|c| (0..300).map(|i| ((i * 7 + c * 13) % 23) as f32 * 0.037 - 0.4).collect()).collect();
    let short = vec![src[0].clone(), src[1][..150].to_vec(), src[2].clone()];
    let mut layouts: Vec<Vec<(usize, usize, f32)>> =
        vec![vec![(0, 0, 0.7)], vec![(0, 0, 0.7), (1, 1, -0.3)], vec![(0, 0, 0.6), (1, 0, 0.45), (1, 1, 1.0)]];
    layouts.push(vec![(0, 0, 0.5), (1, 0, 0.25), (2, 0, 0.125), (2, 1, 0.9)]);
    for taps in &layouts {
        let mut m = [[0.0f32; MAX_CHANNELS]; MAX_CHANNELS];
        for &(s, d, g) in taps {
            m[s][d] = g;
        }
        for input in [&src, &short] {
            for span in [0..300, 17..211, 140..160, 250..400, 5..5] {
                let mut got: Vec<Vec<f32>> = (0..2).map(|d| (0..300).map(|i| (i + d) as f32 * 1e-3).collect()).collect();
                let mut want = got.clone();
                pan::apply_matrix_span(input, span.clone(), &mut got, &m, 0.8);
                for (d, out) in want.iter_mut().enumerate() {
                    for (i, o) in out.iter_mut().enumerate().take(span.end).skip(span.start) {
                        let mut acc = 0.0f32;
                        for (s, row) in m.iter().enumerate().take(input.len()) {
                            if row[d] != 0.0 {
                                acc += input[s].get(i).copied().unwrap_or(0.0) * 0.8 * row[d];
                            }
                        }
                        if m.iter().take(input.len()).any(|row| row[d] != 0.0) {
                            *o += acc;
                        }
                    }
                }
                let bits = |v: &Vec<Vec<f32>>| v.iter().flatten().map(|x| x.to_bits()).collect::<Vec<_>>();
                assert_eq!(bits(&got), bits(&want), "taps {taps:?}, span {span:?}");
            }
        }
    }
}

/// A volume lane through `points` (sample, dB).
fn volume_lane(points: &[(i64, f32)]) -> soundcraft_model::AutomationLane {
    let mut l = soundcraft_model::AutomationLane::new(AutoParam::Volume);
    for &(at, db) in points {
        l.set_point(at, db);
    }
    l
}

/// Volume automation is read at every sample: a breakpoint acts on its own sample, and between
/// breakpoints the gain follows the lane (linear in dB), whatever size the render blocks are. A
/// 480-sample crossfade used to be resolved once per block, so it moved by up to a block and left
/// a hole or not depending on where the block edge fell.
#[test]
fn volume_automation_follows_its_breakpoints_in_any_block_size() {
    let (mut s, a) = session_with_dc(0.5, 8192);
    let b = add_dc_track(&mut s, 0.5, 8192);
    // A falls from 0 to -144 dB across 2760..3240 while B rises, and back across 5760..6240.
    let fall = volume_lane(&[(0, 0.0), (2760, 0.0), (3240, -144.0), (5760, -144.0), (6240, 0.0)]);
    let rise = volume_lane(&[(0, -144.0), (2760, -144.0), (3240, 0.0), (5760, 0.0), (6240, -144.0)]);
    // One track's level at 0 dB, through the pan law.
    let per_track = render_range(&s, Range::new(0, 64), 64)[0][0] / 2.0;
    s.track_mut(a).unwrap().automation.push(fall.clone());
    s.track_mut(b).unwrap().automation.push(rise.clone());
    let want = |i: i64| per_track * (db_to_gain(fall.value_at(i, 0.0)) + db_to_gain(rise.value_at(i, 0.0)));
    for block in [1024, 512, 333, 64] {
        let out = render_range(&s, Range::new(0, 8192), block);
        for (i, &x) in out[0].iter().enumerate() {
            let w = want(i as i64);
            assert!((x - w).abs() <= 1e-5 * w.max(1e-3), "block {block}, sample {i}: {x} vs {w}");
        }
    }
}

/// Delays its input by `n` samples from its first block, like a lookahead limiter, but reports
/// that latency only after its first block and an `idle`, the way a CLAP plugin applies a new
/// latency through a restart (LSP Limiter: 0 at `activate`, a restart request once it processed).
struct LateLatency {
    inner: Box<dyn Plugin>,
    n: usize,
    lines: Vec<std::collections::VecDeque<f32>>,
    processed: bool,
    reported: usize,
    /// What it reports at each `idle` once it has processed (the last one stays).
    steps: std::collections::VecDeque<usize>,
    /// How many times it was prepared.
    prepares: Arc<std::sync::atomic::AtomicUsize>,
}

impl LateLatency {
    /// Prepared, as the host hands it over.
    fn new(n: usize) -> Self {
        Self::stepping(n, &[n])
    }

    /// Delays by `n` from the start, but reports `steps` one `idle` at a time.
    fn stepping(n: usize, steps: &[usize]) -> Self {
        let mut p = LateLatency {
            inner: soundcraft_dsp::create("gain").unwrap(),
            n,
            lines: Vec::new(),
            processed: false,
            reported: 0,
            steps: steps.iter().copied().collect(),
            prepares: Arc::default(),
        };
        p.prepare(48_000.0, 512, 2);
        p
    }
}

impl Plugin for LateLatency {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.inner.prepare(sr, mb, ch);
        self.lines = vec![std::iter::repeat_n(0.0, self.n).collect(); ch];
        self.prepares.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    fn reset(&mut self) {
        self.lines.iter_mut().for_each(|l| l.iter_mut().for_each(|x| *x = 0.0));
    }
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.inner.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        for (c, line) in io.iter_mut().zip(&mut self.lines) {
            for x in c.iter_mut().take(frames) {
                line.push_back(*x);
                *x = line.pop_front().unwrap();
            }
        }
        self.processed = true;
    }
    fn latency(&self) -> usize {
        self.reported
    }
    fn idle(&mut self) {
        if self.processed
            && let Some(r) = self.steps.pop_front()
        {
            self.reported = r;
        }
    }
}

/// A hosted insert that reports its latency only after the first block (on a track, or on the
/// master, whose latency is read before it processes) still lines up from the first sample.
#[test]
fn offline_renders_follow_a_latency_reported_after_the_first_block() {
    for kind in [TrackKind::Audio, TrackKind::Master] {
        let mut s = Session::default();
        s.edit.delay_compensation = true;
        let n = 4096;
        let mut clicks = vec![0.0f32; n];
        for at in [100, 3000] {
            clicks[at] = 0.25;
        }
        s.pool.insert(SourceId(902), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![clicks.clone(), clicks] })));
        let mut tracks = Vec::new();
        for _ in 0..2 {
            let t = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
            let cid = s.new_clip_id();
            s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(cid, "clicks", SourceId(902), 0, 0, n as i64));
            tracks.push(t);
        }
        let target = if kind == TrackKind::Audio { tracks[0] } else { s.add_track(TrackKind::Master, ChannelFormat::Stereo, None) };
        s.track_mut(target).unwrap().mixer.inserts[0] = Some(Insert::new("clap:test.late"));
        let render = |s: &Session| {
            let mut r = RangeRender::new(s, None, Range::new(0, n as i64), 512);
            r.engine().set_external_instances(true);
            r.engine().adopt(vec![PreparedInstance {
                track: target,
                slot: 0,
                id: "clap:test.late".into(),
                ch: 2,
                plugin: Box::new(LateLatency::new(240)),
            }]);
            let mut out = vec![Vec::new(); 2];
            while let Some((chunk, k)) = r.next_block(s) {
                for (o, c) in out.iter_mut().zip(chunk) {
                    o.extend_from_slice(&c[..k]);
                }
            }
            out
        };
        // Both tracks play the clicks: they land where they are on the timeline.
        let out = render(&s);
        assert_eq!(out[0].len(), n);
        assert_eq!(impulse_at(&out[0]), vec![100, 3000], "{kind:?}: the plugin's 240 samples are compensated from the start");
        // The second track flipped: with the two lined up, nothing is left.
        s.track_mut(tracks[1]).unwrap().mixer.phase_invert = true;
        let out = render(&s);
        assert!(out.iter().flatten().all(|x| x.abs() < 1e-6), "{kind:?}: the tracks line up");
    }
}

/// An echo 1000 samples later whose memory survives `reset` and is cleared only by `prepare`,
/// like a VST3 processor: its reset only flushes notes, and activating it again clears its audio.
struct KeepsTail {
    inner: Box<dyn Plugin>,
    ring: Vec<Vec<f32>>,
    pos: usize,
}

impl KeepsTail {
    /// Prepared, as the host hands it over.
    fn new() -> Self {
        let mut p = KeepsTail { inner: soundcraft_dsp::create("gain").unwrap(), ring: Vec::new(), pos: 0 };
        p.prepare(48_000.0, 512, 2);
        p
    }
}

impl Plugin for KeepsTail {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.inner.prepare(sr, mb, ch);
        self.ring = vec![vec![0.0; 1000]; ch];
        self.pos = 0;
    }
    fn reset(&mut self) {}
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.inner.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        for i in 0..frames {
            for (c, ring) in io.iter_mut().zip(&mut self.ring) {
                let old = std::mem::replace(&mut ring[self.pos], c[i]);
                c[i] += 0.5 * old;
            }
            self.pos = (self.pos + 1) % 1000;
        }
    }
}

/// Starting the first block over must not keep what the discarded pass left in an insert whose
/// own reset keeps its audio (a VST3 tail), on any track.
#[test]
fn a_first_block_rendered_again_carries_nothing_from_the_discarded_pass() {
    let mut s = Session::default();
    s.edit.delay_compensation = true;
    let n = 4096;
    let mut clicks = vec![0.0f32; n];
    for at in [100, 3000] {
        clicks[at] = 0.25;
    }
    s.pool.insert(SourceId(903), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![clicks.clone(), clicks] })));
    let mut tracks = Vec::new();
    for slot in ["clap:test.late", "clap:test.tail"] {
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
        let cid = s.new_clip_id();
        s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(cid, "clicks", SourceId(903), 0, 0, n as i64));
        s.track_mut(t).unwrap().mixer.inserts[0] = Some(Insert::new(slot));
        tracks.push(t);
    }
    let mut r = RangeRender::new(&s, None, Range::new(0, n as i64), 512);
    r.engine().set_external_instances(true);
    r.engine().adopt(vec![
        PreparedInstance { track: tracks[0], slot: 0, id: "clap:test.late".into(), ch: 2, plugin: Box::new(LateLatency::new(240)) },
        PreparedInstance { track: tracks[1], slot: 0, id: "clap:test.tail".into(), ch: 2, plugin: Box::new(KeepsTail::new()) },
    ]);
    let mut out = vec![Vec::new(); 2];
    while let Some((chunk, k)) = r.next_block(&s) {
        for (o, c) in out.iter_mut().zip(chunk) {
            o.extend_from_slice(&c[..k]);
        }
    }
    assert_eq!(impulse_at(&out[0]), vec![100, 1100, 3000, 4000], "the clicks and their echoes, and no echo of the first pass");
}

/// Clicks at 100 and 3000 on a stereo track with `plugin` as its insert, rendered in 512-sample
/// blocks: where the clicks land.
fn clicks_through(plugin: LateLatency) -> Vec<usize> {
    let mut s = Session::default();
    s.edit.delay_compensation = true;
    let n = 4096;
    let mut clicks = vec![0.0f32; n];
    for at in [100, 3000] {
        clicks[at] = 0.25;
    }
    s.pool.insert(SourceId(904), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![clicks.clone(), clicks] })));
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(cid, "clicks", SourceId(904), 0, 0, n as i64));
    s.track_mut(t).unwrap().mixer.inserts[0] = Some(Insert::new("clap:test.late"));
    let mut r = RangeRender::new(&s, None, Range::new(0, n as i64), 512);
    r.engine().set_external_instances(true);
    r.engine().adopt(vec![PreparedInstance { track: t, slot: 0, id: "clap:test.late".into(), ch: 2, plugin: Box::new(plugin) }]);
    let mut out = Vec::new();
    while let Some((chunk, k)) = r.next_block(&s) {
        out.extend_from_slice(&chunk[0][..k]);
    }
    impulse_at(&out)
}

/// A plugin whose latency settles in two steps (it changes again on the first block rendered a
/// second time) still lines up: the render starts over until no latency changes.
#[test]
fn a_latency_that_settles_in_two_steps_still_lines_up() {
    assert_eq!(clicks_through(LateLatency::stepping(240, &[120, 240])), vec![100, 3000]);
    assert_eq!(clicks_through(LateLatency::new(240)), vec![100, 3000], "one step");
}

/// An instrument's latency is compensated like an insert's (#1476), so either one reported late
/// renders the first block again (every hosted instance is prepared a second time).
#[test]
fn an_insert_or_instrument_latency_reported_late_renders_the_first_block_again() {
    for insert_too in [false, true] {
        let (mut s, a) = session_with_dc(0.5, 4096);
        let inst = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
        s.track_mut(inst).unwrap().instrument = Some(Insert::new("clap:test.inst"));
        let synth = LateLatency::new(64);
        let prepares = Arc::clone(&synth.prepares);
        let mut adopt = vec![PreparedInstance { track: inst, slot: INSTRUMENT_SLOT, id: "clap:test.inst".into(), ch: 2, plugin: Box::new(synth) }];
        if insert_too {
            s.track_mut(a).unwrap().mixer.inserts[0] = Some(Insert::new("clap:test.late"));
            adopt.push(PreparedInstance { track: a, slot: 0, id: "clap:test.late".into(), ch: 1, plugin: Box::new(LateLatency::new(240)) });
        }
        let mut r = RangeRender::new(&s, None, Range::new(0, 4096), 512);
        r.engine().set_external_instances(true);
        r.engine().adopt(adopt);
        while r.next_block(&s).is_some() {}
        assert_eq!(prepares.load(std::sync::atomic::Ordering::Relaxed), 2, "with an insert reporting late too: {insert_too}");
    }
}

/// A master fader's breakpoint acts on its own sample too.
#[test]
fn master_volume_automation_follows_its_breakpoints_in_any_block_size() {
    let (mut s, _) = session_with_dc(0.5, 4096);
    let dry = render_range(&s, Range::new(0, 64), 64)[0][0];
    let m = s.add_track(TrackKind::Master, ChannelFormat::Stereo, None);
    let lane = volume_lane(&[(0, 0.0), (1500, 0.0), (1501, -144.0), (2600, -144.0), (2700, -6.0)]);
    s.track_mut(m).unwrap().automation.push(lane.clone());
    for block in [1024, 256, 100] {
        let out = render_range(&s, Range::new(0, 4096), block);
        for (i, &x) in out[0].iter().enumerate() {
            let w = dry * db_to_gain(lane.value_at(i as i64, 0.0));
            assert!((x - w).abs() <= 1e-5 * w.max(1e-3), "block {block}, sample {i}: {x} vs {w}");
        }
    }
}

/// `scale` gives what `db_to_gain` gives sample by sample, from a ramp's first sample to its last:
/// silence at or below -144 dB, the cap, NaN, extreme values and one- or two-sample ramps.
#[test]
fn stepped_fader_ramps_match_converting_every_sample() {
    let cases: &[(&str, f32, f32, usize, f32)] = &[
        ("down to silence", 0.0, -144.0, 480, 12.0),
        ("up from silence", -144.0, 0.0, 480, 12.0),
        ("across the cap", 6.0, 18.0, 300, 12.0),
        ("below the floor and back", -200.0, -20.0, 512, 12.0),
        ("flat", -6.0, -6.0, 1024, 12.0),
        ("one sample", -6.0, 3.0, 1, 12.0),
        ("two samples", -6.0, 3.0, 2, 12.0),
        ("empty", 0.0, -6.0, 0, 12.0),
        ("NaN start", f32::NAN, -3.0, 64, 12.0),
        ("long ramp in one block", 0.0, -60.0, 16_384, 12.0),
        ("recover from deep silence", -10_000.0, 0.0, 1024, 12.0),
        ("descend from extreme trim", 10_000.0, -100.0, 1024, 12.0),
        ("no cap", -12.0, 6.0, 1000, f32::INFINITY),
        ("gain helper ceiling", 300.0, 0.0, 1024, f32::INFINITY),
        ("extreme exact endpoint", -1e20, -20.0, 64, 12.0),
        ("negative infinite start", f32::NEG_INFINITY, -20.0, 64, 12.0),
        ("positive infinite end", -20.0, f32::INFINITY, 64, 12.0),
        ("opposite infinities", f32::NEG_INFINITY, f32::INFINITY, 64, 12.0),
    ];
    for &(name, d0, d1, n, max_db) in cases {
        let mut x = vec![1.0f32; n];
        crate::automation::scale(&mut x, d0, d1, max_db);
        for (k, &got) in x.iter().enumerate() {
            let at = if k == 0 {
                d0
            } else if k + 1 == n {
                d1
            } else {
                let t = k as f64 / (n - 1) as f64;
                (f64::from(d0) * (1.0 - t) + f64::from(d1) * t) as f32
            };
            let want = if d0.is_nan() || d1.is_nan() || at.is_nan() { 0.0 } else { db_to_gain(at.min(max_db)) };
            assert!((got - want).abs() <= 1e-5 * want.max(1e-6) || (got == 0.0 && want == 0.0), "{name}, sample {k} of {n}: {got} vs {want}");
        }
        if d0.is_nan() || d1.is_nan() {
            assert!(x.iter().all(|&g| g == 0.0), "{name}: a NaN end is silence");
            continue;
        }
        assert_eq!(x.first().copied().unwrap_or(0.0), if n == 0 { 0.0 } else { db_to_gain(d0.min(max_db)) }, "{name}: first sample exact");
        if n > 1 {
            assert_eq!(x[n - 1], db_to_gain(d1.min(max_db)), "{name}: last sample exact");
        }
    }
}

/// Volume, trim and VCA lanes with breakpoints at different samples add up at every sample, a
/// muted track stays silent, and a render that starts inside a ramp or has breakpoints on block
/// edges reads the same curve.
#[test]
fn summed_fader_lanes_are_read_at_every_sample() {
    let (mut s, a) = session_with_dc(0.5, 12_288);
    let muted = add_dc_track(&mut s, 0.5, 12_288);
    let vca = s.add_track(TrackKind::Vca, ChannelFormat::Mono, None);
    let one_track = render_range(&s, Range::new(0, 64), 64)[0][0] / 2.0;
    s.track_mut(muted).unwrap().mixer.mute = true;
    let vol = volume_lane(&[(0, 0.0), (1024, 0.0), (2048, -30.0), (4096, -6.0)]);
    let mut trim = soundcraft_model::AutomationLane::new(AutoParam::Plugin { slot: u8::MAX, param: "trim".into() });
    for (at, db) in [(0, 0.0), (1500, 0.0), (3000, 6.0)] {
        trim.set_point(at, db);
    }
    let vca_lane = volume_lane(&[(0, 0.0), (5120, 0.0), (7000, -12.0)]);
    let tr = s.track_mut(a).unwrap();
    tr.automation.push(vol.clone());
    tr.automation.push(trim.clone());
    tr.mixer.vca = Some(vca.0);
    s.track_mut(vca).unwrap().automation.push(vca_lane.clone());
    // dB at `i`, from the breakpoints themselves.
    let lin = |pts: &[(i64, f32)], i: i64| match pts.iter().position(|p| p.0 > i) {
        None => pts[pts.len() - 1].1,
        Some(0) => pts[0].1,
        Some(k) => pts[k - 1].1 + (pts[k].1 - pts[k - 1].1) * ((i - pts[k - 1].0) as f32 / (pts[k].0 - pts[k - 1].0) as f32),
    };
    let want = |i: i64| {
        let db = lin(&[(0, 0.0), (1024, 0.0), (2048, -30.0), (4096, -6.0)], i)
            + lin(&[(0, 0.0), (1500, 0.0), (3000, 6.0)], i)
            + lin(&[(0, 0.0), (5120, 0.0), (7000, -12.0)], i);
        one_track * db_to_gain(db.min(12.0))
    };
    for (start, block) in [(0i64, 1024), (0, 512), (1700, 333), (1024, 1024), (2047, 64)] {
        let out = render_range(&s, Range::new(start, 12_288), block);
        for (k, &x) in out[0].iter().enumerate() {
            let i = start + k as i64;
            let w = want(i);
            assert!((x - w).abs() <= 1e-5 * w.max(1e-3), "start {start}, block {block}, sample {i}: {x} vs {w}");
        }
    }
}

/// Consolidate's clip-effect pass, processing every clip's effects across the whole selection
/// (what `render_clips` did before it limited them to the clip and its tail).
fn render_clips_full_span(s: &Session, track: TrackId, range: Range) -> Vec<Vec<f32>> {
    let t = s.track(track).unwrap();
    let len = range.len() as usize;
    let mut out = vec![vec![0.0f32; len]; t.channels().max(1)];
    let mut scratch = Vec::new();
    for c in t.clips().iter().filter(|c| !c.muted && c.range().overlaps(&range)) {
        let params = crate::clips::clip_fx_params(s, c.id.0).unwrap();
        let mut tmp = vec![vec![0.0f32; len]; out.len()];
        crate::clips::render_clip(s, c, range.start, len, &mut tmp, &mut scratch);
        let mut fx = crate::clips::ClipFx::new(48_000.0, tmp.len());
        fx.configure(params);
        for done in (0..len).step_by(4096) {
            let n = (len - done).min(4096);
            let mut block: Vec<Vec<f32>> = tmp.iter().map(|ch| ch[done..done + n].to_vec()).collect();
            fx.process(&mut block, n);
            for (o, b) in out.iter_mut().zip(&block) {
                o[done..done + n].iter_mut().zip(b).for_each(|(x, y)| *x += y);
            }
        }
    }
    out
}

#[test]
fn consolidate_clip_effects_cover_the_clip_and_its_tail() {
    let fx_sets: [&[(&str, f64)]; 3] =
        [&[("comp.lookahead", 5.0), ("comp.threshold", -20.0), ("gain", -6.0)], &[("eq.hpf_on", 1.0), ("gain", 3.0)], &[("eq.low_shelf_gain", 12.0)]];
    for (k, params) in fx_sets.iter().enumerate() {
        let mut s = Session::default();
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
        s.pool.insert(SourceId(900), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![vec![0.5; 4800]] })));
        let cid = s.new_clip_id();
        s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(cid, "dc", SourceId(900), 0, 20_000, 4800));
        for (param, value) in params.iter() {
            s.edit.values.insert(format!("clip_fx.{}.{param}", cid.0), *value);
        }
        let range = Range::new(5_000, 100_000);
        let got = render_clips(&s, t, range);
        let want = render_clips_full_span(&s, t, range);
        assert_eq!(got.len(), want.len());
        assert!(want[0].iter().any(|x| x.abs() > 0.05), "the fixture should sound");
        if k == 0 {
            // The compressor's lookahead output after the clip's end is kept.
            assert!(got[0][20_000 + 4800 - 5_000 + 10].abs() > 1e-3);
        }
        for (i, (a, b)) in got[0].iter().zip(&want[0]).enumerate() {
            assert!((a - b).abs() < 1e-5, "set {k}, sample {i}: {a} vs {b}");
        }
    }
}

/// A clip that starts a few frames into the selection, while the EQ's smoothers are still settling: the
/// effect's 32-frame chunks must line up with the full-span render's.
#[test]
fn consolidate_clip_effects_keep_the_reference_chunk_grid() {
    for offset in [1i64, 31, 32, 33, 1000] {
        let mut s = Session::default();
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
        s.pool.insert(SourceId(900), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![vec![0.5; 4800]] })));
        let cid = s.new_clip_id();
        s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(cid, "dc", SourceId(900), 0, offset, 4800));
        s.edit.values.insert(format!("clip_fx.{}.eq.low_shelf_gain", cid.0), 12.0);
        let range = Range::new(0, 20_000);
        let got = render_clips(&s, t, range);
        let want = render_clips_full_span(&s, t, range);
        for (i, (a, b)) in got[0].iter().zip(&want[0]).enumerate() {
            assert!((a - b).abs() < 1e-5, "clip at {offset}, sample {i}: {a} vs {b}");
        }
    }
}

#[test]
fn consolidate_many_tiny_effect_clips_stays_fast() {
    // Thousands of one-sample clips with effects across a long selection: each one is processed
    // over its own span, not the whole selection.
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    s.pool.insert(SourceId(900), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![vec![0.5; 1]] })));
    for i in 0..2000i64 {
        let cid = s.new_clip_id();
        s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(cid, "x", SourceId(900), 0, i * 1000, 1));
        s.edit.values.insert(format!("clip_fx.{}.gain", cid.0), -6.0);
    }
    let start = std::time::Instant::now();
    let out = render_clips(&s, t, Range::new(0, 4_000_000));
    assert!(start.elapsed() < std::time::Duration::from_secs(10), "{:?}", start.elapsed());
    assert!((out[0][1000] - 0.5 * db_to_gain(-6.0)).abs() < 1e-6);
    assert_eq!(out[0][1001], 0.0);
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// Renders `blocks` stopped blocks, the events in the first one, and returns the last block's peak.
fn live_peak(eng: &mut MixEngine, s: &Session, events: &[(u8, u8, u8)], blocks: usize) -> f32 {
    let mut out = vec![vec![0.0f32; 512]; 2];
    eng.monitor_only = true;
    eng.midi.clear();
    eng.midi.extend(events.iter().map(|&(status, data1, data2)| LiveMidi { offset: 0, port: 0, status, data1, data2 }));
    for _ in 0..blocks {
        eng.render(s, 0, 512, &mut out);
        eng.midi.clear();
        eng.midi_lost = 0;
    }
    peak(&out[0])
}

#[test]
fn live_midi_plays_record_enabled_instruments_while_stopped() {
    let mut s = synth_session(-6.0);
    let t = s.tracks[0].id;
    let mut eng = MixEngine::new(48_000.0, 512);
    // Not record-enabled: the keyboard is not heard, and neither is the clip while stopped.
    assert_eq!(live_peak(&mut eng, &s, &[(0x90, 60, 100)], 8), 0.0);
    s.track_mut(t).unwrap().mixer.record_arm = true;
    assert!(live_peak(&mut eng, &s, &[(0x90, 60, 100)], 8) > 0.01, "a held key sounds");
    assert!(live_peak(&mut eng, &s, &[], 40) > 0.01, "and keeps sounding: a stopped transport is not a seek");
    // The sustain pedal holds the note past its note-off (a note-on with velocity 0 here).
    assert!(live_peak(&mut eng, &s, &[(0xB0, 64, 127), (0x90, 60, 0)], 40) > 0.01);
    assert!(live_peak(&mut eng, &s, &[(0xB0, 64, 0)], 400) < 1e-4, "pedal up releases it");
    // Taking the track out of record releases a held key.
    assert!(live_peak(&mut eng, &s, &[(0x91, 64, 100)], 8) > 0.01);
    s.track_mut(t).unwrap().mixer.record_arm = false;
    assert!(live_peak(&mut eng, &s, &[], 400) < 1e-4);
}

#[test]
fn live_midi_honours_the_track_input_device_and_channel() {
    let mut s = synth_session(-6.0);
    let t = s.tracks[0].id;
    let ports = Arc::new(MidiPorts::default());
    ports.assign("Keys");
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.midi_ports = Some(Arc::clone(&ports));
    let tr = s.track_mut(t).unwrap();
    tr.mixer.input_monitor = true;
    tr.mixer.input = soundcraft_model::MidiInput { device: Some("Pad"), channel: None }.route();
    assert_eq!(live_peak(&mut eng, &s, &[(0x90, 60, 100)], 8), 0.0, "another device");
    s.track_mut(t).unwrap().mixer.input = soundcraft_model::MidiInput { device: Some("Keys"), channel: Some(1) }.route();
    assert_eq!(live_peak(&mut eng, &s, &[(0x90, 60, 100)], 8), 0.0, "another channel");
    assert!(live_peak(&mut eng, &s, &[(0x91, 60, 100)], 8) > 0.01);
}

#[test]
fn live_midi_sounds_on_top_of_the_clips_during_playback() {
    let mut s = synth_session(-6.0);
    s.tracks[0].mixer.record_arm = true;
    let render = |events: &[LiveMidi]| {
        let mut eng = MixEngine::new(48_000.0, 512);
        let mut out = vec![vec![0.0f32; 512]; 2];
        let mut all = Vec::new();
        for b in 0..80 {
            eng.midi.clear();
            if b == 60 {
                eng.midi.extend_from_slice(events);
            }
            eng.render(&s, b * 512, 512, &mut out);
            all.extend_from_slice(&out[0]);
        }
        all
    };
    let (dry, played) = (render(&[]), render(&[LiveMidi { offset: 100, port: 0, status: 0x90, data1: 72, data2: 110 }]));
    // The clip's note ends at 24 000 samples; block 60 starts at 30 720.
    assert_eq!(dry[..30_720 + 100], played[..30_720 + 100], "nothing changes before the key goes down");
    assert!(peak(&played[31_000..]) > peak(&dry[31_000..]) + 0.01);
}

#[test]
fn a_port_that_lost_events_lets_go_of_its_held_key_and_pedal() {
    let mut s = synth_session(-6.0);
    s.tracks[0].mixer.record_arm = true;
    let mut eng = MixEngine::new(48_000.0, 512);
    // A key and the pedal are down, then the queue drops the releases.
    assert!(live_peak(&mut eng, &s, &[(0xB0, 64, 127), (0x90, 60, 100), (0x90, 64, 100), (0x80, 64, 0)], 8) > 0.01);
    eng.midi_lost = midi_port_bit(7);
    assert!(live_peak(&mut eng, &s, &[], 40) > 0.01, "another port's loss leaves them alone");
    eng.midi_lost = midi_port_bit(0);
    assert!(live_peak(&mut eng, &s, &[], 400) < 1e-4, "nothing is left sounding");
    // The pedal went with them: a new note ends at its note-off.
    assert!(live_peak(&mut eng, &s, &[(0x90, 60, 100)], 8) > 0.01);
    assert!(live_peak(&mut eng, &s, &[(0x80, 60, 0)], 400) < 1e-4);
}

/// A record-enabled instrument track whose instrument writes down the MIDI messages it gets.
fn ears_session() -> (Session, TrackId, MixEngine, Arc<std::sync::Mutex<Vec<(usize, [u8; 3])>>>) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let tr = s.track_mut(t).unwrap();
    tr.instrument = Some(Insert::new("clap:test.ears"));
    tr.mixer.record_arm = true;
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let ears = Ears { inner: soundcraft_dsp::create("gain").unwrap(), heard: Arc::clone(&heard) };
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    eng.adopt(vec![PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.ears".into(), ch: 2, plugin: Box::new(ears) }]);
    (s, t, eng, heard)
}

#[test]
fn live_controllers_bend_aftertouch_and_program_reach_the_instrument_at_their_offsets() {
    let (mut s, t, mut eng, heard) = ears_session();
    let ev = |offset, status, data1, data2| LiveMidi { offset, port: 0, status, data1, data2 };
    eng.midi.extend([
        ev(10, 0xB3, 1, 90),       // mod wheel on channel 4: the channel is dropped
        ev(200, 0xE0, 0x7F, 0x7F), // pitch bend, full up
        ev(300, 0xD0, 55, 99),     // channel pressure: one data byte
        ev(301, 0xA0, 60, 70),     // poly pressure
        ev(400, 0xC1, 0xFF, 0xFF), // program change; a data byte above 127 is masked
        ev(410, 0xB0, 64, 127),    // sustain: handled by the host, not passed on
        ev(420, 0xB0, 123, 0),     // all notes off: handled by the host
        ev(430, 0xB0, 126, 0),     // another channel mode message: not passed on
        ev(440, 0xF8, 0, 0),       // not a channel message
        ev(9_999, 0xB0, 7, 100),   // an offset past the block lands on its last sample
    ]);
    render_block(&mut eng, &s, 0);
    let want = vec![
        (0, [0xB0, 121, 0]), // the first block's controller reset
        (10, [0xB0, 1, 90]),
        (200, [0xE0, 0x7F, 0x7F]),
        (300, [0xD0, 55, 0]),
        (301, [0xA0, 60, 70]),
        (400, [0xC0, 0x7F, 0]),
        (511, [0xB0, 7, 100]),
    ];
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), want);
    // Out of record: the controllers go back to what the clips say (a reset; there are none).
    // The reset leaves the volume the device set, so that goes back to MIDI's default.
    eng.midi.clear();
    s.track_mut(t).unwrap().mixer.record_arm = false;
    render_block(&mut eng, &s, 512);
    assert!(heard.lock().unwrap().is_empty());
    render_block(&mut eng, &s, 1024);
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (0, [0xB0, 7, 100])]);
    render_block(&mut eng, &s, 1536);
    assert!(heard.lock().unwrap().is_empty(), "once");
}

/// One playing block at `pos` with `events`; the left channel.
fn live_block(eng: &mut MixEngine, s: &Session, pos: i64, events: &[(u32, u8, u8, u8)]) -> Vec<f32> {
    let mut out = vec![vec![0.0f32; 512]; 2];
    eng.monitor_only = false;
    eng.midi.clear();
    eng.midi.extend(events.iter().map(|&(offset, status, data1, data2)| LiveMidi { offset, port: 0, status, data1, data2 }));
    eng.render(s, pos, 512, &mut out);
    eng.midi.clear();
    out.swap_remove(0)
}

/// A record-enabled synth track with no clips.
fn live_synth_session() -> Session {
    let mut s = synth_session(-6.0);
    s.tracks[0].playlist_mut().unwrap().clips.clear();
    s.tracks[0].mixer.record_arm = true;
    s
}

#[test]
fn several_live_events_in_one_block_play_in_order_at_their_offsets() {
    let s = live_synth_session();
    let mut eng = MixEngine::new(48_000.0, 512);
    // The note starts at its offset, not at the start of the block.
    let out = live_block(&mut eng, &s, 0, &[(300, 0x90, 60, 100)]);
    assert!(out[..300].iter().all(|x| *x == 0.0), "silent before the key goes down");
    assert!(peak(&out[300..]) > 0.001);
    // On and off in one block: the note ends. The tail is over well within a second.
    let mut eng = MixEngine::new(48_000.0, 512);
    live_block(&mut eng, &s, 0, &[(100, 0x90, 60, 100), (400, 0x80, 60, 0)]);
    let tail = (1..100).map(|b| peak(&live_block(&mut eng, &s, b * 512, &[]))).last().unwrap();
    assert!(tail < 1e-4, "{tail}");
    // A release that comes before the key goes down does not end the note that follows.
    let mut eng = MixEngine::new(48_000.0, 512);
    live_block(&mut eng, &s, 0, &[(100, 0x80, 60, 0), (400, 0x90, 60, 100)]);
    let held = (1..100).map(|b| peak(&live_block(&mut eng, &s, b * 512, &[]))).last().unwrap();
    assert!(held > 0.01, "{held}");
    // An offset past the block still plays, in this block.
    let mut eng = MixEngine::new(48_000.0, 512);
    live_block(&mut eng, &s, 0, &[(u32::MAX, 0x90, 60, 100)]);
    assert!(peak(&live_block(&mut eng, &s, 512, &[])) > 0.001);
}

#[test]
fn a_seek_and_a_stop_silence_live_notes() {
    let s = live_synth_session();
    let quiet_after = |then: &dyn Fn(&mut MixEngine) -> i64| {
        let mut eng = MixEngine::new(48_000.0, 512);
        live_block(&mut eng, &s, 0, &[(0, 0xB0, 64, 127), (0, 0x90, 60, 100)]);
        assert!(peak(&live_block(&mut eng, &s, 512, &[])) > 0.01);
        let pos = then(&mut eng);
        (0..100).map(|b| peak(&live_block(&mut eng, &s, pos + b * 512, &[]))).last().unwrap()
    };
    // Playing on: the key and the pedal keep the note.
    assert!(quiet_after(&|_| 1024) > 0.01);
    // A seek (the next block is somewhere else) and a transport reset end it, pedal or not.
    assert!(quiet_after(&|_| 480_000) < 1e-4, "seek");
    assert!(
        quiet_after(&|eng| {
            eng.reset();
            1024
        }) < 1e-4,
        "stop"
    );
}

#[test]
fn muted_inactive_and_solo_shaded_tracks_do_not_sound_live_input() {
    let level = |change: &dyn Fn(&mut Session)| {
        let mut s = live_synth_session();
        change(&mut s);
        let mut eng = MixEngine::new(48_000.0, 512);
        live_block(&mut eng, &s, 0, &[(0, 0x90, 60, 100)]);
        peak(&live_block(&mut eng, &s, 512, &[]))
    };
    assert!(level(&|_| {}) > 0.01);
    assert_eq!(level(&|s| s.tracks[0].mixer.mute = true), 0.0, "muted");
    assert_eq!(level(&|s| s.tracks[0].inactive = true), 0.0, "inactive");
    assert_eq!(
        level(&|s| {
            let other = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
            s.track_mut(other).unwrap().mixer.solo = true;
        }),
        0.0,
        "another track is soloed"
    );
    // A track taken out of record with a key down and put back has no note left over.
    let mut s = live_synth_session();
    let mut eng = MixEngine::new(48_000.0, 512);
    live_block(&mut eng, &s, 0, &[(0, 0x90, 60, 100)]);
    s.tracks[0].mixer.record_arm = false;
    live_block(&mut eng, &s, 512, &[]);
    s.tracks[0].mixer.record_arm = true;
    let tail = (2..100).map(|b| peak(&live_block(&mut eng, &s, b * 512, &[]))).last().unwrap();
    assert!(tail < 1e-4, "{tail}");
}

/// The peak of each of `blocks` playing blocks from `first`, with `events` in block `at`.
fn live_levels(eng: &mut MixEngine, s: &Session, first: i64, blocks: i64, at: i64, events: &[(u32, u8, u8, u8)]) -> Vec<f32> {
    (first..first + blocks).map(|b| peak(&live_block(eng, s, b * 512, if b == at { events } else { &[] }))).collect()
}

#[test]
fn a_clip_note_and_a_live_key_on_one_pitch_do_not_cut_each_other() {
    // The clip plays C4 (60) from 0 to 24 000 samples: blocks 0 to 46.
    let mut s = synth_session(-6.0);
    s.tracks[0].mixer.record_arm = true;
    // The key goes down during the clip's note and stays down past its end: it keeps sounding.
    let mut eng = MixEngine::new(48_000.0, 512);
    let levels = live_levels(&mut eng, &s, 0, 200, 20, &[(0, 0x90, 60, 100)]);
    assert!(levels[199] > 0.01, "the clip's note-off silenced the key that is still down: {}", levels[199]);
    // The key's release then ends it.
    let after = live_levels(&mut eng, &s, 200, 200, 200, &[(0, 0x80, 60, 0)]);
    assert!(after[199] < 1e-4, "{}", after[199]);
    // The other way round: a key pressed and released during the clip's note does not cut it.
    let mut eng = MixEngine::new(48_000.0, 512);
    live_levels(&mut eng, &s, 0, 10, 5, &[(0, 0x90, 60, 100)]);
    let during = live_levels(&mut eng, &s, 10, 30, 10, &[(0, 0x80, 60, 0)]);
    assert!(during[29] > 0.01, "the live release cut the clip's note: {}", during[29]);
    // And the clip's own note-off ends it on time.
    let end = live_levels(&mut eng, &s, 40, 160, -1, &[]);
    assert!(end[159] < 1e-4, "{}", end[159]);
    // Another pitch is not affected by any of this.
    let mut eng = MixEngine::new(48_000.0, 512);
    live_levels(&mut eng, &s, 0, 60, 5, &[(0, 0x90, 72, 100)]);
    assert!(live_levels(&mut eng, &s, 60, 100, -1, &[])[99] > 0.01, "the other key is still down");
}

#[test]
fn clip_notes_end_when_playback_runs_out_while_the_track_is_still_monitored() {
    let mut s = synth_session(-6.0);
    s.tracks[0].mixer.record_arm = true;
    let mut out = vec![vec![0.0f32; 512]; 2];
    // Playback stops by itself in the middle of the clip's note (no reset, as at a range end),
    // and the armed track goes on being rendered for live input.
    let stopped = |eng: &mut MixEngine, out: &mut Vec<Vec<f32>>, live: &[LiveMidi]| {
        eng.monitor_only = true;
        eng.midi.clear();
        eng.midi.extend_from_slice(live);
        eng.render(&s, 5_120, 512, out);
        eng.midi.clear();
        peak(&out[0])
    };
    let mut eng = MixEngine::new(48_000.0, 512);
    assert!(live_levels(&mut eng, &s, 0, 10, -1, &[])[9] > 0.01);
    let tail = (0..200).map(|_| stopped(&mut eng, &mut out, &[])).last().unwrap();
    assert!(tail < 1e-4, "the clip's note was left on: {tail}");
    // A key held on the same pitch at that moment stays, and ends with its own release.
    let mut eng = MixEngine::new(48_000.0, 512);
    live_levels(&mut eng, &s, 0, 10, 5, &[(0, 0x90, 60, 100)]);
    let held = (0..200).map(|_| stopped(&mut eng, &mut out, &[])).last().unwrap();
    assert!(held > 0.01, "{held}");
    stopped(&mut eng, &mut out, &[LiveMidi { offset: 0, port: 0, status: 0x80, data1: 60, data2: 0 }]);
    let released = (0..200).map(|_| stopped(&mut eng, &mut out, &[])).last().unwrap();
    assert!(released < 1e-4, "{released}");
}

#[test]
fn the_clips_sustain_pedal_goes_up_when_playback_runs_out_under_monitoring() {
    use soundcraft_midi::{CtrlEvent, CtrlKind};
    // The clip holds the pedal down from its start and never lifts it before playback ends.
    let mut s = synth_session(-6.0);
    s.tracks[0].mixer.record_arm = true;
    let ClipContent::Midi { sequence } = &mut s.tracks[0].playlist_mut().unwrap().clips[0].content else { panic!("a MIDI clip") };
    sequence.ctrls.push(CtrlEvent { tick: 0, channel: 0, kind: CtrlKind::Cc(64), value: 127 });
    let mut out = vec![vec![0.0f32; 512]; 2];
    let stopped = |eng: &mut MixEngine, out: &mut Vec<Vec<f32>>, live: &[LiveMidi]| {
        eng.monitor_only = true;
        eng.midi.clear();
        eng.midi.extend_from_slice(live);
        eng.render(&s, 5_120, 512, out);
        eng.midi.clear();
        peak(&out[0])
    };
    // Playback stops by itself in the middle of the note (no reset): the note-off alone would
    // leave the instrument sustaining it for as long as the track is monitored.
    let mut eng = MixEngine::new(48_000.0, 512);
    assert!(live_levels(&mut eng, &s, 0, 10, -1, &[])[9] > 0.01);
    let tail = (0..200).map(|_| stopped(&mut eng, &mut out, &[])).last().unwrap();
    assert!(tail < 1e-4, "the clip's pedal kept its note on: {tail}");
    // A key held live on the same pitch stays, and ends with its own release.
    let mut eng = MixEngine::new(48_000.0, 512);
    live_levels(&mut eng, &s, 0, 10, 5, &[(0, 0x90, 60, 100)]);
    let held = (0..200).map(|_| stopped(&mut eng, &mut out, &[])).last().unwrap();
    assert!(held > 0.01, "{held}");
    stopped(&mut eng, &mut out, &[LiveMidi { offset: 0, port: 0, status: 0x80, data1: 60, data2: 0 }]);
    let released = (0..200).map(|_| stopped(&mut eng, &mut out, &[])).last().unwrap();
    assert!(released < 1e-4, "{released}");
}

#[test]
fn a_lost_ports_controllers_are_reset_and_the_other_ports_kept() {
    let (s, _, mut eng, heard) = ears_session();
    let ev = |port, status, data1, data2| LiveMidi { offset: 0, port, status, data1, data2 };
    // Port 0 bends the pitch; port 1 sets the volume.
    eng.midi.extend([ev(0, 0xE0, 0, 0x7F), ev(1, 0xB0, 7, 100)]);
    render_block(&mut eng, &s, 0);
    eng.midi.clear();
    heard.lock().unwrap().clear();
    // Port 0 is unplugged while the track goes on playing port 1: the bend must not stay. The
    // controllers are reset (to the clips' values: there are none) and port 1's volume is sent
    // again.
    eng.midi_lost = midi_port_bit(0);
    render_block(&mut eng, &s, 512);
    eng.midi_lost = 0;
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (0, [0xB0, 7, 100])]);
    // A port that set no controller changes nothing; neither does the same port again.
    eng.midi_lost = midi_port_bit(5) | midi_port_bit(0);
    render_block(&mut eng, &s, 1024);
    assert!(heard.lock().unwrap().is_empty());
}

#[test]
fn a_clip_controller_at_the_start_of_the_block_a_port_is_lost_in_keeps_its_new_value() {
    use soundcraft_midi::{CtrlEvent, CtrlKind, Sequence};
    let (mut s, t, mut eng, heard) = ears_session();
    // The clip sets the mod wheel at its start and again 24 ticks in: sample 600 at 120 bpm.
    let mut seq = Sequence::default();
    seq.ctrls.push(CtrlEvent { tick: 0, channel: 0, kind: CtrlKind::Cc(1), value: 10 });
    seq.ctrls.push(CtrlEvent { tick: 24, channel: 0, kind: CtrlKind::Cc(1), value: 90 });
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "c", 0, 24_000, seq));
    // A device bends the pitch in the block before the one that starts at sample 600.
    eng.midi.push(LiveMidi { offset: 0, port: 0, status: 0xE0, data1: 0, data2: 0x7F });
    render_block(&mut eng, &s, 88);
    eng.midi.clear();
    heard.lock().unwrap().clear();
    // The device goes away. Its bend is taken back (a reset, then the clip's value as it stood
    // before this block), and only then come the clip's events of this block: the mod wheel
    // ends at the value the clip gives it here, not at the one from before.
    eng.midi_lost = midi_port_bit(0);
    render_block(&mut eng, &s, 600);
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (0, [0xB0, 1, 10]), (0, [0xB0, 1, 90])]);
}

#[test]
fn the_clips_sustain_pedal_is_not_put_down_again_when_a_device_goes_away_while_stopped() {
    use soundcraft_midi::{CtrlEvent, CtrlKind};
    // The clip holds the pedal down from its start; playback runs out in the middle of it.
    let mut s = synth_session(-6.0);
    s.tracks[0].mixer.record_arm = true;
    let ClipContent::Midi { sequence } = &mut s.tracks[0].playlist_mut().unwrap().clips[0].content else { panic!("a MIDI clip") };
    sequence.ctrls.push(CtrlEvent { tick: 0, channel: 0, kind: CtrlKind::Cc(64), value: 127 });
    let mut out = vec![vec![0.0f32; 512]; 2];
    let mut eng = MixEngine::new(48_000.0, 512);
    live_levels(&mut eng, &s, 0, 10, -1, &[]);
    let mut stopped = |eng: &mut MixEngine, lost: u64, live: &[LiveMidi]| {
        eng.monitor_only = true;
        eng.midi_lost = lost;
        eng.midi.clear();
        eng.midi.extend_from_slice(live);
        eng.render(&s, 5_120, 512, &mut out);
        eng.midi.clear();
        eng.midi_lost = 0;
        peak(&out[0])
    };
    let ev = |port, status, data1, data2| LiveMidi { offset: 0, port, status, data1, data2 };
    // Stopped, two devices play: one bends the pitch and is then unplugged. The controllers are
    // set again from the clips, whose pedal is down at this position and will never come up.
    stopped(&mut eng, 0, &[ev(0, 0xE0, 0, 0x7F)]);
    stopped(&mut eng, midi_port_bit(0), &[]);
    // A key of the other device sounds while it is held, and ends with its release.
    stopped(&mut eng, 0, &[ev(1, 0x90, 64, 100)]);
    let held = (0..20).map(|_| stopped(&mut eng, 0, &[])).last().unwrap();
    assert!(held > 0.01, "the live note plays: {held}");
    stopped(&mut eng, 0, &[ev(1, 0x80, 64, 0)]);
    let tail = (0..200).map(|_| stopped(&mut eng, 0, &[])).last().unwrap();
    assert!(tail < 1e-4, "the clips' pedal held the live note: {tail}");
}

#[test]
fn a_volume_or_pan_left_by_a_device_that_went_away_goes_back_to_the_midi_default() {
    use soundcraft_midi::{CtrlEvent, CtrlKind, Sequence};
    let ev = |port, status, data1, data2| LiveMidi { offset: 0, port, status, data1, data2 };
    let lost = |eng: &mut MixEngine, s: &Session, pos: i64, bits: u64| {
        eng.midi.clear();
        eng.midi_lost = bits;
        render_block(eng, s, pos);
        eng.midi_lost = 0;
    };
    // Port 0 turns the volume down to nothing and the pan hard left, and is unplugged. The
    // reset of the controllers does not touch those two: they are set to MIDI's defaults.
    let (s, _, mut eng, heard) = ears_session();
    eng.midi.extend([ev(0, 0xB0, 7, 0), ev(0, 0xB0, 10, 0), ev(0, 0xB0, 1, 50)]);
    render_block(&mut eng, &s, 0);
    heard.lock().unwrap().clear();
    lost(&mut eng, &s, 512, midi_port_bit(0));
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (0, [0xB0, 7, 100]), (0, [0xB0, 10, 64])]);
    lost(&mut eng, &s, 1024, midi_port_bit(0));
    assert!(heard.lock().unwrap().is_empty(), "once");
    // A device that is still there has the say: its volume is sent again, no default.
    let (s, _, mut eng, heard) = ears_session();
    eng.midi.extend([ev(1, 0xB0, 7, 90), ev(0, 0xB0, 7, 0)]);
    render_block(&mut eng, &s, 0);
    heard.lock().unwrap().clear();
    lost(&mut eng, &s, 512, midi_port_bit(0));
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (0, [0xB0, 7, 90])]);
    // That device is the one whose volume the instrument has now: when it goes too, the default.
    lost(&mut eng, &s, 1024, midi_port_bit(1));
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (0, [0xB0, 7, 100])]);
    // So have the clips: their volume at this position, no default.
    let (mut s, t, mut eng, heard) = ears_session();
    let mut seq = Sequence::default();
    seq.ctrls.push(CtrlEvent { tick: 0, channel: 0, kind: CtrlKind::Cc(7), value: 80 });
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "c", 0, 24_000, seq));
    render_block(&mut eng, &s, 0);
    eng.midi.push(ev(0, 0xB0, 7, 0));
    render_block(&mut eng, &s, 512);
    heard.lock().unwrap().clear();
    lost(&mut eng, &s, 1024, midi_port_bit(0));
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (0, [0xB0, 7, 80])]);
    // The track leaves record with the volume down: the next block's reset is followed by the
    // default as well.
    let (mut s, t, mut eng, heard) = ears_session();
    eng.midi.push(ev(0, 0xB0, 7, 0));
    render_block(&mut eng, &s, 0);
    eng.midi.clear();
    s.track_mut(t).unwrap().mixer.record_arm = false;
    render_block(&mut eng, &s, 512);
    heard.lock().unwrap().clear();
    render_block(&mut eng, &s, 1024);
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (0, [0xB0, 7, 100])]);
}

#[test]
fn a_volume_the_full_controller_table_forgot_is_reset_only_when_its_own_device_goes() {
    let ev = |port, status, data1, data2| LiveMidi { offset: 0, port, status, data1, data2 };
    let (s, _, mut eng, heard) = ears_session();
    // Keys (port 0) sets the volume. A third device then sets so many controllers that the
    // table forgets that value, and Pad (port 1) bends the pitch.
    eng.midi.push(ev(0, 0xB0, 7, 30));
    render_block(&mut eng, &s, 0);
    eng.midi.clear();
    eng.midi.extend((0..crate::live_midi::MAX_LIVE_CTRLS as u8).map(|n| ev(2, 0xB0, 20 + n, 1)));
    eng.midi.push(ev(1, 0xE0, 0, 0x7F));
    render_block(&mut eng, &s, 512);
    let lost = |eng: &mut MixEngine, pos: i64, port: u8| {
        heard.lock().unwrap().clear();
        eng.midi.clear();
        eng.midi_lost = midi_port_bit(port);
        render_block(eng, &s, pos);
        eng.midi_lost = 0;
        heard.lock().unwrap().iter().filter(|(_, m)| m[1] == 7 || m[1] == 121).map(|(_, m)| *m).collect::<Vec<_>>()
    };
    // Pad goes: the controllers are reset for its bend, but the volume is Keys', who is still
    // there, and is left alone.
    assert_eq!(lost(&mut eng, 1024, 1), [[0xB0, 121, 0]]);
    // Keys goes: now the volume goes back to the default.
    assert_eq!(lost(&mut eng, 1536, 0), [[0xB0, 121, 0], [0xB0, 7, 100]]);
    // Two devices set the volume one after the other, and the table forgets both values. The
    // instrument has the later one: when the earlier setter goes, it stays.
    eng.midi.extend([ev(0, 0xB0, 7, 20), ev(3, 0xB0, 7, 30), ev(0, 0xE0, 0, 0x7F)]);
    eng.midi.extend((0..crate::live_midi::MAX_LIVE_CTRLS as u8).map(|n| ev(2, 0xB0, 20 + n, 2)));
    render_block(&mut eng, &s, 2048);
    assert_eq!(lost(&mut eng, 2560, 0), [[0xB0, 121, 0]], "the later setter is still there");
    assert_eq!(lost(&mut eng, 3072, 3), [[0xB0, 121, 0], [0xB0, 7, 100]]);
}

#[test]
fn a_clip_volume_moved_earlier_by_the_track_delay_counts_as_set_when_a_device_goes_away() {
    use soundcraft_midi::{CtrlEvent, CtrlKind, Sequence};
    let ev = |port, status, data1, data2| LiveMidi { offset: 0, port, status, data1, data2 };
    // The clip sets the volume at tick 960; the track's MIDI delay of -960 ticks plays it at 0.
    let (mut s, t, mut eng, heard) = ears_session();
    let mut seq = Sequence::default();
    seq.ctrls.push(CtrlEvent { tick: 960, channel: 0, kind: CtrlKind::Cc(7), value: 80 });
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "c", 0, 48_000, seq));
    s.edit.values.insert(format!("rtp.{}.delay", t.0), -960.0);
    render_block(&mut eng, &s, 0);
    // A device turns the volume down and is unplugged, long before tick 960.
    eng.midi.push(ev(0, 0xB0, 7, 0));
    render_block(&mut eng, &s, 512);
    heard.lock().unwrap().clear();
    eng.midi.clear();
    eng.midi_lost = midi_port_bit(0);
    render_block(&mut eng, &s, 1024);
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), vec![(0, [0xB0, 121, 0]), (0, [0xB0, 7, 80])], "the clip's volume, not the default");
}

/// Notes as they reach the instrument: (sample, pitch, on), counting the samples it has
/// processed (tangents fork: swing tests).
struct Timed {
    inner: Box<dyn Plugin>,
    elapsed: usize,
    heard: Arc<std::sync::Mutex<Vec<(usize, u8, bool)>>>,
}

impl Plugin for Timed {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.inner.prepare(sr, mb, ch);
    }
    fn reset(&mut self) {
        self.inner.reset();
    }
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.inner.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.inner.process(io, frames);
        self.elapsed += frames;
    }
    fn note_on(&mut self, offset: usize, note: u8, _velocity: u8) {
        self.heard.lock().unwrap().push((self.elapsed + offset, note, true));
    }
    fn note_off(&mut self, offset: usize, note: u8) {
        self.heard.lock().unwrap().push((self.elapsed + offset, note, false));
    }
}

#[test]
fn swing_delays_the_off_beat_sixteenths_live_and_offline_alike() {
    // tangents fork: `Swing`. Four 16ths, 120 bpm at 48 kHz: a tick is 25 samples.
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    s.track_mut(t).unwrap().instrument = Some(Insert::new("clap:test.timed"));
    let mut seq = soundcraft_midi::Sequence::default();
    for (i, pitch) in [60u8, 62, 64, 65].into_iter().enumerate() {
        seq.notes.push(soundcraft_midi::Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start: 240 * i as i64, length: 240 });
    }
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, 48_000 * 2, seq));
    let n = 36_000;
    let timed = || {
        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let plugin = Timed { inner: soundcraft_dsp::create("gain").unwrap(), elapsed: 0, heard: Arc::clone(&heard) };
        (PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.timed".into(), ch: 2, plugin: Box::new(plugin) }, heard)
    };
    let live = |amount: f32| {
        let (inst, heard) = timed();
        let mut eng = MixEngine::new(48_000.0, 512);
        eng.set_external_instances(true);
        eng.swing = Some(Arc::new(Swing::new(amount)));
        eng.adopt(vec![inst]);
        let mut pos = 0;
        while pos < n {
            render_block(&mut eng, &s, pos as i64);
            pos += 512;
        }
        heard.lock().unwrap().clone()
    };
    let ons = |h: &[(usize, u8, bool)]| h.iter().filter(|e| e.2).map(|e| e.0).collect::<Vec<_>>();
    assert_eq!(ons(&live(0.0)), vec![0, 6000, 12_000, 18_000], "straight");
    let full = live(1.0);
    assert_eq!(ons(&full), vec![0, 9000, 12_000, 21_000], "the off-beat 16ths half a 16th (3000 samples) late");
    // Each note ends before the next begins: nothing overlaps or comes out of order.
    let mut last_on = 0;
    for p in [60u8, 62, 64, 65] {
        let on = full.iter().find(|e| e.1 == p && e.2).unwrap().0;
        let off = full.iter().find(|e| e.1 == p && !e.2).unwrap().0;
        assert!(last_on <= on && on < off, "{p}: {on}..{off}");
        last_on = on;
    }
    assert_eq!(ons(&live(0.5)), vec![0, 7500, 12_000, 19_500]);
    // Offline (a bounce) plays the same.
    let (inst, heard) = timed();
    let mut r = RangeRender::new(&s, None, Range::new(0, n as i64), 512);
    r.engine().set_external_instances(true);
    r.engine().adopt(vec![inst]);
    r.set_swing(Some(Arc::new(Swing::new(1.0))));
    while r.next_block(&s).is_some() {}
    assert_eq!(*heard.lock().unwrap(), full, "offline as live");
    // A track's own amount wins over the global one, live and offline alike.
    let own = |offline: bool| {
        let sw = Swing::new(0.0);
        sw.set_track(t, Some(1.0));
        sw.set_track(soundcraft_model::TrackId(t.0 + 1000), Some(0.5));
        let (inst, heard) = timed();
        if offline {
            let mut r = RangeRender::new(&s, None, Range::new(0, n as i64), 512);
            r.engine().set_external_instances(true);
            r.engine().adopt(vec![inst]);
            r.set_swing(Some(Arc::new(sw)));
            while r.next_block(&s).is_some() {}
        } else {
            let mut eng = MixEngine::new(48_000.0, 512);
            eng.set_external_instances(true);
            eng.swing = Some(Arc::new(sw));
            eng.adopt(vec![inst]);
            let mut pos = 0;
            while pos < n {
                render_block(&mut eng, &s, pos as i64);
                pos += 512;
            }
        }
        heard.lock().unwrap().clone()
    };
    assert_eq!(own(false), full, "the track's own full swing over a straight global");
    assert_eq!(own(true), full, "offline as live");
    let global_only = {
        let sw = Swing::new(1.0);
        sw.set_track(t, Some(0.0));
        let (inst, heard) = timed();
        let mut eng = MixEngine::new(48_000.0, 512);
        eng.set_external_instances(true);
        eng.swing = Some(Arc::new(sw));
        eng.adopt(vec![inst]);
        let mut pos = 0;
        while pos < n {
            render_block(&mut eng, &s, pos as i64);
            pos += 512;
        }
        heard.lock().unwrap().clone()
    };
    assert_eq!(ons(&global_only), vec![0, 6000, 12_000, 18_000], "its own straight over a full global");
}

/// tangents fork: a free-running clip under a short transport loop.
fn ramp_session(start: i64, len: usize) -> (Session, TrackId) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let ramp: Vec<f32> = (0..len).map(|i| 0.1 + 0.8 * i as f32 / len as f32).collect();
    s.pool.insert(SourceId(902), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: 48_000, channels: vec![ramp] })));
    let id = s.new_clip_id();
    if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
        pl.clips.push(Clip::audio(id, "ramp", SourceId(902), 0, start, len as i64));
    }
    (s, t)
}

/// The left output of `total` samples played from 0, the transport looping over `0..loop_end`
/// (none: straight on), with `free` as the free-running tracks' setting.
fn played(s: &Session, loop_end: Option<i64>, free: Option<Arc<FreeRun>>, total: usize) -> Vec<f32> {
    const BLOCK: usize = 64;
    let mut eng = MixEngine::new(48_000.0, BLOCK);
    eng.free_run = free;
    let mut out = vec![vec![0.0; BLOCK]; 2];
    let (mut pos, mut clock, mut got) = (0i64, 0i64, Vec::new());
    while got.len() < total {
        if loop_end.is_some_and(|e| pos >= e) {
            pos = 0;
        }
        let n = loop_end.map_or(BLOCK, |e| BLOCK.min((e - pos) as usize));
        eng.free_clock = Some(clock);
        eng.render(s, pos, n, &mut out);
        got.extend_from_slice(&out[0][..n]);
        pos += n as i64;
        clock += n as i64;
    }
    got.truncate(total);
    got
}

/// The first index where `a` and `b` differ (by more than rounding), if any.
fn first_diff(a: &[f32], b: &[f32]) -> Option<usize> {
    if a.len() != b.len() {
        return Some(a.len().min(b.len()));
    }
    a.iter().zip(b).position(|(x, y)| (x - y).abs() > 1e-6)
}

#[test]
fn a_free_running_clip_plays_on_through_loop_wraps_and_repeats_or_not() {
    let (start, len, wrap) = (100i64, 1000usize, 300i64);
    let (s, t) = ramp_session(start, len);
    let total = 3 * len;
    let straight = played(&s, None, None, total);
    // Not free: each wrap starts the clip again from its first 200 samples.
    let looped = played(&s, Some(wrap), None, total);
    assert_eq!(first_diff(&looped[350..450], &looped[50..150]), None, "restarts with the loop");
    for repeat in [true, false] {
        let free = Arc::new(FreeRun::default());
        assert!(free.set(t, Some(repeat)));
        let got = played(&s, Some(wrap), Some(free), total);
        // Its first pass, through two wraps, is the clip as on a straight timeline.
        let end = (start as usize) + len;
        assert_eq!(first_diff(&got[..end], &straight[..end]), None, "repeat {repeat}: one whole pass");
        assert!(got[700] > got[400] && got[400] > got[150], "past the wraps it goes on (later in the ramp is louder)");
        let after = &got[end..end + len];
        if repeat {
            assert_eq!(first_diff(after, &straight[start as usize..end]), None, "then again from its beginning, at once");
        } else {
            assert!(after.iter().all(|x| *x == 0.0), "once: then silent");
        }
    }
    // Without a clock (offline, stopped): one pass of the timeline as always.
    let free = Arc::new(FreeRun::default());
    free.set(t, Some(true));
    let mut eng = MixEngine::new(48_000.0, 64);
    eng.free_run = Some(free);
    let mut out = vec![vec![0.0; 64]; 2];
    eng.render(&s, 128, 64, &mut out);
    assert_eq!(first_diff(&out[0][..64], &straight[128..192]), None);
}

/// tangents fork: the app's click override wins over the session's setting, both ways, and an
/// offline render (no metronome) never clicks.
#[test]
fn the_click_override_wins_over_the_session_and_never_reaches_a_render() {
    let s = Session::default();
    assert!(!s.edit.click);
    let loud = |eng: &mut MixEngine, s: &Session| {
        let mut out = vec![vec![0.0f32; 4096]; 2];
        eng.render(s, 0, 4096, &mut out);
        out.iter().flatten().any(|x| *x != 0.0)
    };
    let mut eng = MixEngine::new(48_000.0, 4096);
    eng.metronome = true;
    assert!(!loud(&mut eng, &s), "the session's click is off");
    eng.click = Some(true);
    assert!(loud(&mut eng, &s), "switched on by the app");
    let mut on = Session::default();
    on.edit.click = true;
    eng.click = Some(false);
    assert!(!loud(&mut eng, &on), "switched off by the app");
    let mut offline = MixEngine::new(48_000.0, 4096);
    offline.click = Some(true);
    assert!(!loud(&mut offline, &s), "no metronome, no click");
}

/// tangents fork: a track sent to MIDI out puts what its instrument is told into its ring, at
/// when the block is heard; with its internal sound off it is silent and still sends; a
/// render (no `out_ns`) sends nothing and keeps it silent.
#[test]
fn a_sending_track_tells_its_ring_and_internal_off_silences_it() {
    let s = synth_session(-6.0);
    let t = s.tracks[0].id;
    let out = Arc::new(MidiOut::new());
    let peak = |o: &[Vec<f32>]| o.iter().flatten().fold(0.0_f32, |p, x| p.max(x.abs()));
    let run = |eng: &mut MixEngine, ns: Option<f64>| {
        let mut all = vec![Vec::new(), Vec::new()];
        let mut pos = 0;
        while pos < 30_000 {
            eng.out_ns = ns.map(|n| n + pos as f64 * 1e9 / 48_000.0);
            let mut o = vec![vec![0.0f32; 480]; 2];
            eng.render(&s, pos, 480, &mut o);
            for (a, b) in all.iter_mut().zip(o) {
                a.extend(b);
            }
            pos += 480;
        }
        all
    };
    // Sending, heard: on and off at their times (the note is 960 ticks = 24 000 samples).
    assert!(out.set(t, Some(OutFlags { send: true, internal: true })));
    let mut eng = MixEngine::new(48_000.0, 480);
    eng.midi_out = Some(Arc::clone(&out));
    let heard = run(&mut eng, Some(5e9));
    let mut got = Vec::new();
    out.drain(|tr, ns, m| got.push((tr, ns, m)));
    let notes: Vec<_> = got.iter().filter(|e| e.2[0] & 0xE0 == 0x80).copied().collect();
    assert_eq!(notes.len(), 2, "{got:?}");
    assert_eq!((notes[0].1, notes[0].2), (5_000_000_000, [0x90, 60, 100]));
    assert_eq!((notes[1].2[0], notes[1].2[1]), (0x80, 60));
    assert!((notes[1].1 as f64 - (5e9 + 0.5e9)).abs() < 1e3, "half a second later: {}", notes[1].1);
    assert!(got.iter().all(|e| e.0 == t && e.2[0] & 0x0F == 0), "no channel here");
    assert!(peak(&heard) > 0.01, "internal on: heard");
    // Internal off: silent, still sends.
    assert!(out.set(t, Some(OutFlags { send: true, internal: false })));
    let mut eng = MixEngine::new(48_000.0, 480);
    eng.midi_out = Some(Arc::clone(&out));
    let quiet = run(&mut eng, Some(0.0));
    let mut n = 0;
    out.drain(|_, _, m| n += usize::from(m[0] == 0x90));
    assert_eq!((peak(&quiet), n), (0.0, 1));
    // A render: no time, nothing sent, still silent.
    let mut eng = MixEngine::new(48_000.0, 480);
    eng.midi_out = Some(Arc::clone(&out));
    let rendered = run(&mut eng, None);
    let mut n = 0;
    out.drain(|_, _, _| n += 1);
    assert_eq!((peak(&rendered), n), (0.0, 0));
}

/// tangents fork: the chord field's pitch maps. A note sounds at its map's pitch (strong notes,
/// on a beat or a beat long, by the strong map), the MIDI tap sends that pitch too, and a note
/// ends at the pitch it started with though the map changed under it. A change that waits for
/// a free-clock moment lands when a block passes it.
#[test]
fn pitch_maps_repitch_notes_and_note_offs_match_what_sounded() {
    use soundcraft_midi::{Note, Sequence};
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let mut seq = Sequence::default();
    // 120 bpm: a beat is 24 000 samples. A strong note on beat 1, a weak one off the beat.
    seq.notes.push(Note { pitch: 60, velocity: 100, release_velocity: 64, channel: 0, start: 0, length: 960 });
    seq.notes.push(Note { pitch: 62, velocity: 100, release_velocity: 64, channel: 0, start: 600, length: 120 });
    seq.notes.push(Note { pitch: 62, velocity: 100, release_velocity: 64, channel: 0, start: 1920, length: 120 });
    let cid = s.new_clip_id();
    let tr = s.track_mut(t).unwrap();
    tr.playlist_mut().unwrap().clips.push(Clip::midi(cid, "n", 0, 48_000 * 4, seq));
    tr.instrument = Some(Insert::new("subtractive_synth"));
    let out = Arc::new(MidiOut::new());
    assert!(out.set(t, Some(OutFlags { send: true, internal: true })));
    let maps = Arc::new(PitchMaps::new());
    let mut m = PitchMap::identity();
    m.strong[60] = 64;
    m.weak[62] = 65;
    m.strong[62] = 67;
    assert!(maps.set(t, &m, None));
    let mut eng = MixEngine::new(48_000.0, 480);
    eng.midi_out = Some(Arc::clone(&out));
    eng.pitch_maps = Some(Arc::clone(&maps));
    let mut pos = 0;
    let mut events = Vec::new();
    while pos < 120_000 {
        eng.out_ns = Some(pos as f64 * 1e9 / 48_000.0);
        eng.free_clock = Some(pos);
        if pos == 12_000 {
            // Mid-note, at once: 60 now maps elsewhere, its note-off still ends 64.
            let mut n = PitchMap::identity();
            n.strong[60] = 48;
            n.weak[62] = 50;
            assert!(maps.set(t, &n, None));
        }
        if pos == 36_000 {
            // Waits for sample 48 000 (the third note, on beat 3): it is played by the new map.
            let mut n = PitchMap::identity();
            n.strong[62] = 74;
            assert!(maps.set(t, &n, Some(48_000)));
        }
        let mut o = vec![vec![0.0f32; 480]; 2];
        eng.render(&s, pos, 480, &mut o);
        out.drain(|_, _, msg| events.push((msg[0] & 0xF0, msg[1])));
        pos += 480;
    }
    assert_eq!(
        events.iter().filter(|e| e.0 == 0x90 || e.0 == 0x80).copied().collect::<Vec<_>>(),
        vec![(0x90, 64), (0x90, 50), (0x80, 50), (0x80, 64), (0x90, 74), (0x80, 74)],
        "strong 60 at 64 ends at 64; weak 62 by the changed map; the waiting change lands on time"
    );
}

/// tangents fork: a looped offline render (`RangeRender::set_passes`, the export) plays as the
/// transport loops it live: a free-running one-shot goes on across the passes (pass 2 differs
/// from pass 1, as live), a plain one does not, and both match the live loop sample for sample.
#[test]
fn looped_renders_play_the_passes_as_live_looping_does() {
    let (start, len, wrap) = (100i64, 1000usize, 300i64);
    let (s, t) = ramp_session(start, len);
    let render = |free: Option<Arc<FreeRun>>| {
        let mut r = RangeRender::new(&s, None, Range::new(0, wrap), 64);
        r.set_free_run(free);
        r.set_passes(3, 0);
        let mut got = Vec::new();
        while let Some((b, n)) = r.next_block(&s) {
            got.extend_from_slice(&b[0][..n]);
        }
        got
    };
    let w = wrap as usize;
    let plain = render(None);
    assert_eq!(plain.len(), 3 * w);
    assert_eq!(first_diff(&plain[w..2 * w], &plain[..w]), None, "not free: every pass the same");
    assert_eq!(first_diff(&plain, &played(&s, Some(wrap), None, 3 * w)), None, "as live");
    let free = Arc::new(FreeRun::default());
    assert!(free.set(t, Some(true)));
    let got = render(Some(Arc::clone(&free)));
    assert!(first_diff(&got[w..2 * w], &got[..w]).is_some(), "free: pass 2 goes on");
    assert_eq!(first_diff(&got, &played(&s, Some(wrap), Some(free), 3 * w)), None, "as live");
}

/// tangents fork: a looped render's tail lets the last notes ring out after the last pass and
/// ends after half a second of silence, at most its cap.
#[test]
fn a_looped_render_has_a_tail_until_silence() {
    let s = synth_session(-6.0);
    let len = 48_000usize;
    let count = |passes: u32, tail: usize| {
        let mut r = RangeRender::new(&s, None, Range::new(0, len as i64), 1024);
        r.set_passes(passes, tail);
        let mut n = 0;
        let mut last_loud = 0;
        while let Some((b, k)) = r.next_block(&s) {
            if b.iter().any(|c| c[..k].iter().any(|x| x.abs() > 1e-5)) {
                last_loud = n + k;
            }
            n += k;
        }
        (n, last_loud)
    };
    let (one, _) = count(1, 480_000);
    let (three, loud) = count(3, 480_000);
    let quiet = 24_000;
    assert!(one >= len + quiet && one < len + quiet + 2048 + 48_000, "{one}");
    assert!(three >= 3 * len + quiet && three < 3 * len + quiet + 2048 + 48_000, "{three}");
    assert!(loud > 2 * len, "the third pass sounds: {loud}");
    assert_eq!(count(3, 0).0, 3 * len, "no tail asked for");
    assert!(count(1, 1000).0 <= len + 1000, "capped");
}

/// tangents fork: the click is told apart from the rest of the output (`click_part`), so the
/// session record can leave it out: the output less it is the output without a click.
#[test]
fn the_click_is_told_apart_from_the_output() {
    let s = synth_session(-6.0);
    let render = |click: bool| {
        let mut eng = MixEngine::new(48_000.0, 4096);
        eng.metronome = true;
        eng.click = Some(click);
        let mut o = vec![vec![0.0f32; 4096]; 2];
        eng.render(&s, 0, 4096, &mut o);
        let part = eng.click_part().map(<[f32]>::to_vec);
        (o, part)
    };
    let (with, part) = render(true);
    let (without, none) = render(false);
    assert!(none.is_none());
    let part = part.unwrap();
    assert!(part.iter().any(|x| x.abs() > 0.01), "there is a click");
    for (w, wo) in with.iter().zip(&without) {
        assert!(w.iter().zip(wo).zip(&part).all(|((a, b), c)| (a - c - b).abs() < 1e-6));
    }
}

/// tangents fork: a code pattern's passes (`FreeRun::set_passes`). The clip holds two passes of
/// generated notes (the second written one arrangement length on, past the clip's end): played
/// live, the first pass plays, then the second, then the first again, as the free clock counts
/// the wraps; a looped offline render (the export) plays them the same; without the entry only
/// the first pass plays. A verbatim note is never re-pitched by the chord field.
#[test]
fn pattern_passes_play_in_turn_and_verbatim_notes_keep_their_pitch() {
    use soundcraft_midi::{Note, Sequence};
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    s.track_mut(t).unwrap().instrument = Some(Insert::new("clap:test.timed"));
    // 120 bpm, 48 kHz: a beat is 960 ticks, 24 000 samples. The arrangement is one beat.
    let note = |pitch: u8, channel: u8, start: i64| Note { pitch, velocity: 100, release_velocity: 64, channel, start, length: 240 };
    let mut seq = Sequence::default();
    seq.notes.push(note(60, 14, 0));
    seq.notes.push(note(72, 14, 960));
    seq.notes.push(note(50, 13, 480));
    let cid = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "p", 0, 24_000, seq));
    let maps = Arc::new(PitchMaps::new());
    let up: [u8; 128] = std::array::from_fn(|i| (i as u8).saturating_add(1).min(127));
    assert!(maps.set(t, &PitchMap { weak: up, strong: up }, None));
    let timed = || {
        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let plugin = Timed { inner: soundcraft_dsp::create("gain").unwrap(), elapsed: 0, heard: Arc::clone(&heard) };
        (PreparedInstance { track: t, slot: INSTRUMENT_SLOT, id: "clap:test.timed".into(), ch: 2, plugin: Box::new(plugin) }, heard)
    };
    let ons = |h: &[(usize, u8, bool)]| h.iter().filter(|e| e.2).map(|e| (e.0, e.1)).collect::<Vec<_>>();
    // Live: three passes, the transport wrapping at 24 000 and the free clock running on.
    let live = |free: Option<Arc<FreeRun>>| {
        let (inst, heard) = timed();
        let mut eng = MixEngine::new(48_000.0, 480);
        eng.set_external_instances(true);
        eng.free_run = free;
        eng.pitch_maps = Some(Arc::clone(&maps));
        eng.adopt(vec![inst]);
        for clock in (0..72_000).step_by(480) {
            eng.free_clock = Some(clock);
            let mut o = vec![vec![0.0f32; 480]; 2];
            eng.render(&s, clock % 24_000, 480, &mut o);
        }
        let h = heard.lock().unwrap().clone();
        ons(&h)
    };
    let free = Arc::new(FreeRun::default());
    assert!(free.set_passes(t, Some((2, 960))));
    // The verbatim 50 is in the first pass only.
    let want = vec![(0, 61), (12_000, 50), (24_000, 73), (48_000, 61), (60_000, 50)];
    assert_eq!(live(Some(Arc::clone(&free))), want, "pass 1, pass 2, pass 1 again; 50 as written");
    assert_eq!(live(None), vec![(0, 61), (12_000, 50), (24_000, 61), (36_000, 50), (48_000, 61), (60_000, 50)], "no entry: the first pass");
    // The export: three looped passes offline.
    let (inst, heard) = timed();
    let mut r = RangeRender::new(&s, None, Range::new(0, 24_000), 480);
    r.engine().set_external_instances(true);
    r.engine().adopt(vec![inst]);
    r.set_free_run(Some(free));
    r.set_pitch_maps(Some(Arc::new(maps.snapshot())));
    r.set_passes(3, 0);
    while r.next_block(&s).is_some() {}
    let h = heard.lock().unwrap().clone();
    assert_eq!(ons(&h), want, "the export plays the passes as live");
}

#[test]
fn a_hits_variation_rides_on_its_release_velocity() {
    use crate::{MAX_VARIATIONS, release_for, variation_of};
    for v in 0..MAX_VARIATIONS {
        assert_eq!(variation_of(release_for(v)), v);
    }
    // Every note made before variations (64), and recorded or imported ones (0 to 64), play the first.
    assert!((0..=64).all(|rv| variation_of(rv) == 0));
    assert_eq!(release_for(0), 64);
    assert_eq!(variation_of(release_for(200)), MAX_VARIATIONS - 1, "clamped to the last");
}

/// tangents fork: a device parameter's lane goes out with the notes: at the block it changes in,
/// as the device's messages (NRPN 99, 98, 6, 38 in order), thinned, and afresh after a jump.
/// Stopped or rendered, nothing.
#[test]
fn a_device_parameter_lane_goes_out_in_the_tracks_ring_with_its_notes() {
    let mut s = synth_session(-6.0);
    let t = s.tracks[0].id;
    let mut lane = soundcraft_model::AutomationLane::new(crate::instrument_automation::instrument_param("nrpn14:3:96"));
    lane.set_point(0, 0.0);
    lane.set_point(48_000, 16_383.0);
    s.track_mut(t).unwrap().automation.push(lane);
    let mut cc = soundcraft_model::AutomationLane::new(crate::instrument_automation::instrument_param("cc:74"));
    cc.set_point(0, 10.0);
    s.track_mut(t).unwrap().automation.push(cc);
    let out = Arc::new(MidiOut::new());
    assert!(out.set(t, Some(OutFlags { send: true, internal: true })));
    let mut eng = MixEngine::new(48_000.0, 64);
    eng.midi_out = Some(Arc::clone(&out));
    let mut got = Vec::new();
    for pos in (0..48_000).step_by(64) {
        eng.out_ns = Some(pos as f64 * 1e9 / 48_000.0);
        let mut o = vec![vec![0.0f32; 64]; 2];
        eng.render(&s, pos, 64, &mut o);
        out.drain(|_, ns, m| got.push((ns, m)));
    }
    let ccs: Vec<_> = got.iter().filter(|e| e.1[0] == 0xB0).copied().collect();
    // The flat lane once; the ramp in whole NRPN sequences, before the first note.
    assert_eq!(ccs.iter().filter(|e| e.1[1] == 74).count(), 1);
    assert_eq!(ccs.iter().find(|e| e.1[1] == 74).map(|e| e.1[2]), Some(10));
    let first_note = got.iter().position(|e| e.1[0] == 0x90).unwrap();
    assert!(got[..first_note].iter().any(|e| e.1 == [0xB0, 99, 3]), "the parameters lead the notes");
    let nrpn: Vec<[u8; 3]> = ccs.iter().filter(|e| matches!(e.1[1], 99 | 98 | 6 | 38)).map(|e| e.1).collect();
    assert_eq!(nrpn.len() % 4, 0);
    for q in nrpn.chunks(4) {
        assert_eq!([q[0][1], q[1][1], q[2][1], q[3][1]], [99, 98, 6, 38]);
        assert_eq!([q[0][2], q[1][2]], [3, 96]);
    }
    // Thinned: a second of ramp at 64-sample blocks would be 750 sends; at most one per 4 ms.
    let sends = nrpn.len() / 4;
    assert!(sends > 100 && sends <= 251, "{sends}");
    // Rising.
    let values: Vec<u16> = nrpn.chunks(4).map(|q| (u16::from(q[2][2]) << 7) | u16::from(q[3][2])).collect();
    assert!(values.windows(2).all(|w| w[1] > w[0]), "{values:?}");
    // A jump: sent afresh, once.
    eng.out_ns = Some(2e9);
    let mut o = vec![vec![0.0f32; 64]; 2];
    eng.render(&s, 0, 64, &mut o);
    let mut again = Vec::new();
    out.drain(|_, _, m| again.push(m));
    assert!(again.contains(&[0xB0, 74, 10]) && again.contains(&[0xB0, 99, 3]), "{again:?}");
    // A render (no time): nothing.
    let mut r = MixEngine::new(48_000.0, 64);
    r.midi_out = Some(Arc::clone(&out));
    r.render(&s, 0, 64, &mut o);
    out.drain(|_, _, _| panic!("a render sends nothing"));
}

/// tangents fork: a burst of DC (2400 frames) sent to an aux return with a plate reverb, the
/// track itself not to main: only the return is heard.
fn burst_into_reverb() -> Session {
    let (mut s, t) = session_with_dc(0.5, 2400);
    let bus = s.add_bus("Verb", ChannelFormat::Stereo);
    let aux = s.add_track(TrackKind::Aux, ChannelFormat::Stereo, Some("Verb"));
    let a = s.track_mut(aux).unwrap();
    a.mixer.input = Route::Bus(bus);
    a.mixer.inserts[0] = Some(Insert::new("plate_reverb"));
    let tr = s.track_mut(t).unwrap();
    tr.mixer.output = Route::None;
    let mut send = soundcraft_model::SendSlot::new(Route::Bus(bus));
    send.level_db = 0.0;
    tr.mixer.sends[0] = Some(send);
    s
}

/// The loudest sample of `out`'s first `n` frames.
fn peak_of(out: &[Vec<f32>], n: usize) -> f32 {
    out.iter().flat_map(|c| c.iter().take(n)).fold(0.0_f32, |m, x| m.max(x.abs()))
}

#[test]
fn a_dry_reset_lets_the_aux_reverb_ring_out_and_a_full_one_ends_it() {
    let s = burst_into_reverb();
    let mut m = MixEngine::new(48_000.0, 512);
    let mut out = vec![vec![0.0; 512]; 2];
    for k in 0..8 {
        m.render(&s, k * 512, 512, &mut out);
    }
    assert!(peak_of(&out, 512) > 1e-3, "the reverb sounds while playing");
    // A transport stop: the track stops, the return rings on, quieter block by block.
    m.reset_dry();
    m.monitor_only = true;
    let mut peaks = Vec::new();
    for k in 0..40 {
        m.render(&s, 4096 + k * 512, 512, &mut out);
        peaks.push(peak_of(&out, 512));
    }
    assert!(peaks[0] > 1e-4, "the tail goes on after the stop: {peaks:?}");
    let early = peaks[..10].iter().copied().fold(0.0_f32, f32::max);
    let late = peaks[30..].iter().copied().fold(0.0_f32, f32::max);
    assert!(late < early, "and decays: {early} then {late}");
    // A full reset (a seek, a second stop): silence at once.
    m.reset();
    m.render(&s, 4096 + 40 * 512, 512, &mut out);
    assert_eq!(peak_of(&out, 512), 0.0);
}

#[test]
fn a_dry_reset_with_nothing_on_an_effect_is_silent_at_once() {
    let (s, _) = session_with_dc(0.5, 48_000);
    let mut m = MixEngine::new(48_000.0, 512);
    let mut out = vec![vec![0.0; 512]; 2];
    m.render(&s, 0, 512, &mut out);
    assert!(peak_of(&out, 512) > 0.1);
    m.reset_dry();
    m.monitor_only = true;
    m.render(&s, 512, 512, &mut out);
    assert_eq!(peak_of(&out, 512), 0.0, "the dry signal stops at once");
}

/// tangents fork: a DC track to main and sent (at -6 dB) to an aux return without effects, and a
/// master track; `dry` false: the track not to main, `send` false: no send.
fn aux_solo_session(dry: bool, send: bool) -> (Session, TrackId) {
    let (mut s, t) = session_with_dc(0.5, 48_000);
    let bus = s.add_bus("Verb", ChannelFormat::Stereo);
    let aux = s.add_track(TrackKind::Aux, ChannelFormat::Stereo, Some("Verb"));
    s.track_mut(aux).unwrap().mixer.input = Route::Bus(bus);
    let master = s.add_track(TrackKind::Master, ChannelFormat::Stereo, None);
    let tr = s.track_mut(t).unwrap();
    if !dry {
        tr.mixer.output = Route::None;
    }
    if send {
        let mut snd = soundcraft_model::SendSlot::new(Route::Bus(bus));
        snd.level_db = -6.0;
        tr.mixer.sends[0] = Some(snd);
    }
    (s, master)
}

/// The left output of `total` samples from 0 in blocks of `block`, with modulation `m`.
fn aux_solo_render(s: &Session, m: Option<Arc<crate::Modulation>>, block: usize, total: usize) -> Vec<f32> {
    let mut eng = MixEngine::new(48_000.0, block);
    eng.modulation = m;
    let mut out = vec![vec![0.0; block]; 2];
    let mut left = Vec::with_capacity(total);
    let mut pos = 0;
    while left.len() < total {
        let n = block.min(total - left.len());
        eng.render(s, pos, n, &mut out);
        left.extend_from_slice(&out[0][..n]);
        pos += n as i64;
    }
    left
}

fn aux_solo_set(on: bool) -> Option<Arc<crate::Modulation>> {
    Some(Arc::new(crate::Modulation::new(0, 1, Vec::new()).with_aux_solo(on)))
}

fn close(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

#[test]
fn the_aux_solo_takes_the_dry_signal_out_of_main_and_keeps_the_returns_fed() {
    let (full, _) = aux_solo_session(true, true);
    let (wet, _) = aux_solo_session(false, true);
    let (dry, _) = aux_solo_session(true, false);
    let n = 4096;
    let f = aux_solo_render(&full, None, 512, n);
    let w = aux_solo_render(&wet, None, 512, n);
    let d = aux_solo_render(&dry, None, 512, n);
    assert!(w[100] > 0.01 && d[100] > 0.1, "both parts sound: wet {} dry {}", w[100], d[100]);
    // Off (set off, or no table at all): everything.
    assert!(close(&aux_solo_render(&full, aux_solo_set(false), 512, n), &f));
    // On: the returns alone, from the first sample (a start does not fade in).
    let on = aux_solo_render(&full, aux_solo_set(true), 512, n);
    assert!(close(&on, &w), "{} vs {}", on[100], w[100]);
}

/// A lane on main switches it on and off where it says, fading over a few milliseconds (no
/// click), the same at any block size.
#[test]
fn an_aux_solo_lane_switches_it_in_its_span_without_a_click_at_any_block_size() {
    let (mut full, master) = aux_solo_session(true, true);
    let (wet, _) = aux_solo_session(false, true);
    let mut lane = soundcraft_model::AutomationLane::new(crate::aux_solo_param());
    for (at, v) in [(0, 0.0), (4799, 0.0), (4800, 1.0), (9599, 1.0), (9600, 0.0)] {
        lane.set_point(at, v);
    }
    full.track_mut(master).unwrap().automation.push(lane);
    let n = 14_400;
    let (plain, _) = aux_solo_session(true, true);
    let f = aux_solo_render(&plain, None, 1024, n);
    let w = aux_solo_render(&wet, None, 1024, n);
    let out = aux_solo_render(&full, None, 1024, n);
    let ramp = (crate::AUX_SOLO_RAMP_S * 48_000.0) as usize;
    assert!(close(&out[..4800], &f[..4800]), "off before the span");
    assert!(close(&out[4800 + ramp + 1..9600], &w[4800 + ramp + 1..9600]), "the returns alone in it");
    assert!(close(&out[9600 + ramp + 1..], &f[9600 + ramp + 1..]), "everything again after it");
    // The dry signal goes and comes over the ramp, a small step a sample (it is 0.35 here).
    let jump = out[1..].iter().zip(&out).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
    assert!(jump < 0.01 && f[100] - w[100] > 0.1, "the largest step between samples {jump}");
    // Playback's small blocks render what a bounce's large ones do.
    for block in [37, 128, 512] {
        assert!(close(&aux_solo_render(&full, None, block, n), &out), "block {block}");
    }
}

/// The matrix on main's aux solo decides it over the setting.
#[test]
fn the_matrix_drives_the_aux_solo_over_its_setting() {
    let (full, master) = aux_solo_session(true, true);
    let (wet, _) = aux_solo_session(false, true);
    let n = 2048;
    let row = |v: f32, set: bool| {
        let target = crate::ModTarget { track: master, param: crate::ModParam::AuxSolo, range: crate::ModRange::Steps { min: 0.0, max: 1.0 }, rest: None };
        let conn = crate::ModConnection {
            signal: Arc::from([v].as_slice()),
            ratio: 1.0,
            depth: 1.0,
            gain: 1.0,
            targets: vec![crate::ModLink::full(target)],
            live: None,
            driven: None,
            scope: crate::ModScope::default(),
        };
        Some(Arc::new(crate::Modulation::new(0, 48_000, vec![conn]).with_aux_solo(set)))
    };
    assert!(close(&aux_solo_render(&full, row(1.0, false), 512, n), &aux_solo_render(&wet, None, 512, n)));
    assert!(close(&aux_solo_render(&full, row(0.0, true), 512, n), &aux_solo_render(&full, None, 512, n)));
}

/// The address of the instance in insert `slot` of `t` (to tell instances apart).
fn instance_at(eng: &MixEngine, t: TrackId, slot: usize) -> Option<usize> {
    let p = eng.strips.get(&t)?.plugins.get(slot)?.as_ref()?;
    Some(std::ptr::from_ref(p.plugin.as_ref()).cast::<()>() as usize)
}

#[test]
fn moved_inserts_keep_their_instances_and_a_reorder_without_the_move_makes_new_ones() {
    let mut s = synth_session(-6.0);
    let t = s.tracks[0].id;
    let mixer = &mut s.track_mut(t).unwrap().mixer;
    mixer.inserts[0] = Some(Insert::new("saturator"));
    mixer.inserts[2] = Some(Insert::new("room_reverb"));
    let mut eng = MixEngine::new(48_000.0, 512);
    render_block(&mut eng, &s, 0);
    let (sat, rev) = (instance_at(&eng, t, 0), instance_at(&eng, t, 2));
    assert!(sat.is_some() && rev.is_some());
    let mut moved = s.clone();
    moved.track_mut(t).unwrap().mixer.inserts.swap(0, 2);
    // Where each old slot went: 0 → 2, 2 → 0.
    let mut to: Vec<usize> = (0..INSERT_SLOTS_FOR_TESTS).collect();
    to.swap(0, 2);
    eng.move_inserts(t, &to);
    render_block(&mut eng, &moved, 512);
    assert_eq!((instance_at(&eng, t, 0), instance_at(&eng, t, 2)), (rev, sat), "the same instances, moved");
    // The same order change told nothing: both are made anew.
    render_block(&mut eng, &s, 1024);
    let fresh = (instance_at(&eng, t, 0), instance_at(&eng, t, 2));
    assert!(fresh.0 != sat && fresh.0 != rev && fresh.1 != sat && fresh.1 != rev, "made anew");
    // Not a permutation: nothing moves.
    eng.move_inserts(t, &[0, 0, 1]);
    eng.move_inserts(t, &[5, 1, 0]);
    render_block(&mut eng, &s, 1536);
    assert_eq!((instance_at(&eng, t, 0), instance_at(&eng, t, 2)), fresh);
}

const INSERT_SLOTS_FOR_TESTS: usize = soundcraft_model::INSERT_SLOTS;

/// tangents fork: a depth moved by the matrix is read as each note starts, live in any block
/// size as offline: the notes cross over in the order of their thresholds as it rises.
#[test]
fn a_moving_chord_depth_is_read_at_each_note_live_as_offline() {
    use crate::{ModConnection, ModLink, ModParam, ModRange, ModScope, ModTarget, Modulation, NoteSounds, PitchMap, PitchMaps};
    use soundcraft_midi::{Note, Sequence};
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let mut seq = Sequence::default();
    // Eight notes over two beats (48 000 samples), the depth from 0 to 100 % across them.
    for (i, pitch) in [60u8, 62, 60, 62, 60, 62, 60, 62].into_iter().enumerate() {
        seq.notes.push(Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start: i as i64 * 240, length: 120 });
    }
    let cid = s.new_clip_id();
    let tr = s.track_mut(t).unwrap();
    tr.playlist_mut().unwrap().clips.push(Clip::midi(cid, "n", 0, 48_000, seq));
    tr.instrument = Some(Insert::new("subtractive_synth"));
    let mut full = PitchMap::identity();
    (full.strong[60], full.weak[60], full.strong[62], full.weak[62]) = (64, 64, 67, 67);
    // 60 moves from 30 %, 62 from 60 %.
    let mut limits = PitchMap { weak: [0; 128], strong: [0; 128] };
    (limits.strong[60], limits.weak[60], limits.strong[62], limits.weak[62]) = (30, 30, 60, 60);
    let maps = Arc::new(PitchMaps::new());
    maps.set_noted(t, (&full, Some(Arc::new(NoteSounds::new(PitchMap::identity(), limits, Vec::new())))), None, None);
    let target = ModTarget { track: t, param: ModParam::ChordDepth, range: ModRange::Linear { min: 0.0, max: 100.0 }, rest: None };
    let signal: Arc<[f32]> = (0..1000).map(|i| i as f32 / 1000.0).collect();
    let conn = ModConnection { signal, ratio: 1.0, depth: 1.0, gain: 1.0, targets: vec![ModLink::full(target)], live: None, driven: None, scope: ModScope::default() };
    let table = Arc::new(Modulation::new(0, 1920, vec![conn]));
    let live = |block: usize| {
        let mut eng = MixEngine::new(48_000.0, block);
        eng.pitch_maps = Some(Arc::clone(&maps));
        eng.modulation = Some(Arc::clone(&table));
        let mut got = Vec::new();
        while got.len() < 48_000 {
            let n = block.min(48_000 - got.len());
            let mut o = vec![vec![0.0f32; n]; 2];
            eng.free_clock = Some(got.len() as i64);
            eng.render(&s, got.len() as i64, n, &mut o);
            got.extend_from_slice(&o[0]);
        }
        got
    };
    let want = live(480);
    // The same written out: at 0, 12.5, 25 … 87.5 % the notes from their thresholds on.
    let mut plain = s.clone();
    let mut seq = Sequence::default();
    for (i, pitch) in [60u8, 62, 60, 62, 64, 67, 64, 67].into_iter().enumerate() {
        seq.notes.push(Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start: i as i64 * 240, length: 120 });
    }
    plain.track_mut(t).unwrap().playlist_mut().unwrap().clips = vec![Clip::midi(cid, "n", 0, 48_000, seq)];
    let mut eng = MixEngine::new(48_000.0, 480);
    let mut got = Vec::new();
    for pos in (0..48_000).step_by(480) {
        let mut o = vec![vec![0.0f32; 480]; 2];
        eng.free_clock = Some(pos);
        eng.render(&plain, pos, 480, &mut o);
        got.extend_from_slice(&o[0]);
    }
    assert!(got.iter().any(|x| x.abs() > 0.01) && got == want, "each note at the depth it starts at");
    let mut r = RangeRender::new(&s, None, Range::new(0, 48_000), 480);
    r.set_pitch_maps(Some(Arc::new(maps.snapshot())));
    r.set_modulation(Some(Arc::clone(&table)));
    let mut off = Vec::new();
    while let Some((b, n)) = r.next_block(&s) {
        off.extend_from_slice(&b[0][..n]);
    }
    assert!(off[..48_000] == want[..], "offline as live");
}

/// tangents fork: a sensor on a track's contraption moves what follows it, the engine itself
/// keeping its cell: the same in any block size, and in a render with cells of its own.
#[test]
fn a_contraptions_sensor_moves_its_targets_live_as_offline() {
    use crate::{ModConnection, ModLink, ModParam, ModRange, ModScope, ModSensor, ModTarget, Modulation, live_cell, live_value};
    use soundcraft_midi::{Note, Sequence};
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let mut seq = Sequence::default();
    for i in 0..4i64 {
        seq.notes.push(Note { pitch: 60, velocity: 120, release_velocity: 64, channel: 0, start: i * 480, length: 120 });
    }
    let cid = s.new_clip_id();
    let tr = s.track_mut(t).unwrap();
    tr.playlist_mut().unwrap().clips.push(Clip::midi(cid, "n", 0, 48_000, seq));
    let mut plate = Insert::new("tg-plate");
    plate.params.insert("sensors".into(), 1.0);
    tr.instrument = Some(plate);
    let cell = live_cell(0.5);
    let target = ModTarget { track: t, param: ModParam::Pan, range: ModRange::Linear { min: -1.0, max: 1.0 }, rest: None };
    let conn = |cell: &Arc<std::sync::atomic::AtomicU32>| ModConnection {
        signal: Arc::from(Vec::new()),
        ratio: 1.0,
        depth: 1.0,
        gain: 1.0,
        targets: vec![ModLink::full(target.clone())],
        live: Some(Arc::clone(cell)),
        driven: None,
        scope: ModScope::default(),
    };
    let sensor = ModSensor::new(t, crate::INSTRUMENT_SLOT, 0, 0, Arc::clone(&cell));
    let table = Arc::new(Modulation::new(0, 1920, vec![conn(&cell)]).with_sensors(vec![sensor]));
    let live = |block: usize, table: &Arc<Modulation>| {
        let mut eng = MixEngine::new(48_000.0, block);
        eng.modulation = Some(Arc::clone(table));
        let mut got = [Vec::new(), Vec::new()];
        while got[0].len() < 48_000 {
            let n = block.min(48_000 - got[0].len());
            let mut o = vec![vec![0.0f32; n]; 2];
            eng.free_clock = Some(got[0].len() as i64);
            eng.render(&s, got[0].len() as i64, n, &mut o);
            got[0].extend_from_slice(&o[0]);
            got[1].extend_from_slice(&o[1]);
        }
        got
    };
    let want = live(480, &table);
    assert!((live_value(&cell) - 0.5).abs() > 0.01, "the engine keeps the sensor's cell: {}", live_value(&cell));
    // (Held where it rests, the pan stays in the middle: the sensor is what moves it.)
    let rest = live_cell(0.5);
    let held = live(480, &Arc::new(Modulation::new(0, 1920, vec![conn(&rest)])));
    assert!(want[0].iter().any(|x| x.abs() > 0.01) && want != held, "the sensor pans the sheet");
    // (To a rounding: the sheet itself is not the same to the last bit in other blocks.)
    let far = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
    assert!(far(&want[0], &held[0]) > 0.01, "by more than a rounding");
    assert!(far(&live(100, &table)[0], &want[0]) < 1e-5, "the same in blocks of any length");
    // A render: the live cell left far off must not count, the render's own does.
    cell.store(1.0f32.to_bits(), std::sync::atomic::Ordering::Relaxed);
    let mut r = RangeRender::new(&s, None, Range::new(0, 48_000), 1024);
    r.set_modulation(Some(Arc::new(table.frozen())));
    let mut off = Vec::new();
    while let Some((b, n)) = r.next_block(&s) {
        off.extend_from_slice(&b[0][..n]);
    }
    assert!(far(&off[..48_000], &want[0]) < 1e-5, "offline as live");
    assert_eq!(live_value(&cell), 1.0, "and leaves the live cell alone");
    // A physics transformer on the sensor's row: the ball follows the reading, here too (no
    // controls thread serves a sensor), the same in any block size; all defaults, it is the
    // reading itself.
    // (A table each time: its sensor's ball starts on the reading.)
    let with = |p: crate::physics::Physics| {
        let sensor = ModSensor::new(t, crate::INSTRUMENT_SLOT, 0, 0, Arc::clone(&cell)).with_physics(Some((p, 2.0)));
        Arc::new(Modulation::new(0, 1920, vec![conn(&cell)]).with_sensors(vec![sensor]))
    };
    let heavy = crate::physics::Physics { inertia: 1.0, friction: 0.0, ..Default::default() };
    let ball = live(480, &with(heavy));
    assert!(far(&ball[0], &want[0]) > 0.01, "a heavy ball goes its own way");
    assert!(far(&live(100, &with(heavy))[0], &ball[0]) < 1e-5, "the same in blocks of any length");
    assert!(far(&live(480, &with(Default::default()))[0], &want[0]) < 1e-5, "all defaults: the reading itself");
}
