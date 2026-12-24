use super::*;
use crate::app::projects::Projects;
use crate::model::project::Store;
use crate::recording;
use crate::tempdir::TempDir;
use soundcraft_engine::model::TrackKind;
use soundcraft_playback::record::Recorder;
use std::path::Path;

const T0: u64 = 1_000_000_000;

/// Input channel `c`'s sample at free-clock `p`: a level of its own, plus where it is (so a file
/// shows exactly which samples of which input it holds).
fn tone(c: usize, p: i64) -> f32 {
    0.1 * (c as f32 + 1.0) + p.rem_euclid(1000) as f32 / 20_000.0
}

struct Rig {
    a: Tangents,
    t: TrackId,
    rate: u32,
    bar: i64,
    root: std::path::PathBuf,
}

/// An app on a project in `root` with an empty audio track, its helper open on a detached
/// four-channel input, no wait, the free clock heard at `T0` half a bar in; every other track
/// muted, so a bounce is the audio track's.
fn rig(root: &TempDir) -> Rig {
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    let others: Vec<TrackId> = a.studio.engine.session().tracks.iter().filter(|x| x.kind != TrackKind::Master).map(|x| x.id).collect();
    for o in others {
        a.studio.action("mute", |s, k| s.set_mute(k, o, true)).unwrap();
    }
    let _ = a.update(Message::AddAudio);
    let t = a.audio.first().map(|x| x.track).unwrap();
    let rate = a.studio.engine.session().sample_rate.hz();
    a.use_recorder(Recorder::detached(rate, 4));
    a.rec.open = Some(t);
    let bar = a.studio.samples_at(a.studio.ticks_per_bar());
    let origin = a.studio.samples_at(a.studio.loop_range().0);
    a.rec.fake_clock = Some((origin + bar / 2, T0));
    Rig { a, t, rate, bar, root: root.to_path_buf() }
}

impl Rig {
    fn ns(&self, p: i64) -> u64 {
        let (h, at) = self.a.rec.fake_clock.unwrap();
        (at as i64 + (p - h) * 1_000_000_000 / i64::from(self.rate)) as u64
    }

    fn feed(&mut self, from: i64, to: i64) {
        let mut p = from;
        while p < to {
            let n = (to - p).min(4096);
            let data: Vec<f32> = (p..p + n).flat_map(|q| (0..4).map(move |c| tone(c, q))).collect();
            self.a.rec.recorder.as_ref().unwrap().feed(&data, self.ns(p));
            p += n;
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let ns = self.ns(to);
        self.a.rec.fake_clock = Some((to, ns));
    }

    /// A take of two whole bars, kept: the first sample kept on the free clock (the bar line
    /// after the take began).
    fn take(&mut self) -> i64 {
        self.a.rec.open = Some(self.t);
        if self.a.rec.lane.is_none() {
            self.a.start_take(self.t).unwrap_or_else(|e| panic!("{e}"));
        }
        let start = self.a.rec.take.as_ref().map(|k| k.start).unwrap();
        let from = self.a.rec.fake_clock.unwrap().0;
        // The first bar line from the take's start (a hair before it counts).
        let origin = self.a.studio.samples_at(self.a.studio.loop_range().0);
        let bar_line = origin + (start - self.bar / 16 - origin).div_euclid(self.bar) * self.bar + self.bar;
        self.feed(from, bar_line + 2 * self.bar + self.bar / 4);
        self.a.rec_tick();
        assert!(self.a.rec_space(), "space stops it");
        self.a.rec_tick();
        assert!(self.a.rec.take.is_none(), "{:?}", self.a.status);
        self.a.rec_lane_keep();
        assert!(self.a.rec.lane.is_none(), "{:?}", self.a.status);
        self.a.sync();
        bar_line
    }

    /// Multitrack on, inputs 1, 2 and 4 picked, a take: its first sample.
    fn group_take(&mut self) -> i64 {
        self.a.record(RecMsg::Multi(self.t.0));
        self.a.record(RecMsg::Pick(self.t.0, 3));
        self.take()
    }

    fn chans(&self) -> Vec<TrackId> {
        self.a.multi_of(self.t).unwrap().chans.iter().map(|c| TrackId(c.track)).collect()
    }

    fn mix(&mut self, m: MixMsg) {
        let _ = self.a.update(Message::Mix(m));
    }

    fn sub(&mut self, m: SubMsg) {
        let _ = self.a.update(sub(self.t, m));
    }

    /// The arrangement bounced: (left, right).
    fn bounce(&mut self) -> (Vec<f32>, Vec<f32>) {
        let wav = self.root.join("bounce.wav");
        self.a.studio.bounce(&wav).unwrap();
        let (mut ch, _) = recording::read_wav(&wav).unwrap();
        let r = ch.pop().unwrap();
        let l = ch.pop().unwrap_or_else(|| r.clone());
        (l, r)
    }

    /// The files in the takes folder.
    fn takes(&self) -> usize {
        std::fs::read_dir(self.a.takes_dir()).map_or(0, Iterator::count)
    }
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

#[test]
fn a_group_is_one_track_its_channels_hidden_engine_tracks_in_its_folder() {
    let root = TempDir::new("tangents-multi");
    let mut r = rig(&root);
    let tracks = r.a.studio.track_count();
    r.a.record(RecMsg::Multi(r.t.0));
    assert_eq!(crate::multitrack::picks(&r.a.rec_of(r.t), 4), vec![0, 1], "first on: inputs 1 and 2");
    r.a.record(RecMsg::Pick(r.t.0, 3));
    let start = r.take();
    assert_eq!(r.a.status.as_ref().map(|s| s.0.as_str()), Some("kept 2 bars"));
    let g = r.a.multi_of(r.t).expect("a group");
    assert_eq!(g.chans.iter().map(|c| c.input).collect::<Vec<_>>(), vec![0, 1, 3]);
    let s = r.a.studio.engine.session_arc();
    let folder = s.track(r.t).unwrap();
    assert_eq!(folder.kind, TrackKind::Folder, "the track itself is the folder");
    for (c, m) in g.chans.iter().zip(r.chans()) {
        let x = s.track(m).unwrap();
        assert!(x.kind == TrackKind::Audio && x.hidden && x.folder == Some(r.t) && x.channels() == 1, "a hidden mono audio track in it");
        assert_eq!(x.mixer.output, folder.mixer.input, "into the folder's bus");
        // Each channel's take is an ordinary take: its own file, the input from the bar line.
        let src = x.clips().first().and_then(|c| c.source()).and_then(|id| s.pool.get(id)).unwrap();
        assert_eq!((src.buffer.channels.len(), src.frames() as i64), (1, 2 * r.bar));
        assert!((0..src.frames()).step_by(997).all(|i| (src.buffer.channels[0][i] - tone(c.input, start + i as i64)).abs() < 1e-6));
    }
    // One track of the sixteen; its channels in no listing.
    assert_eq!(r.a.studio.track_count(), tracks, "one track: the group");
    let shown: Vec<TrackId> = r.a.studio.audio_tracks().iter().map(|x| x.track).collect();
    assert_eq!(shown, vec![r.t]);
    let ids = r.chans();
    let hidden = |id: u64| ids.iter().any(|m| m.0 == id);
    assert!(!r.a.every_channel().iter().any(|c| matches!(c, Channel::Audio(id) if hidden(*id))), "not in the mixer");
    assert!(!r.a.tab_order().iter().any(|c| matches!(c, Channel::Audio(id) if hidden(*id))), "not in the tabs");
    let stems = super::super::arrangement::stem_tracks(&s);
    assert!(!stems.iter().any(|x| hidden(x.0.0)) && stems.iter().any(|x| x.0 == r.t), "the group's stem, none of the channels'");
    let cli = r.a.music_tracks();
    assert!(!cli.iter().any(|x| hidden(x.0.0)) && cli.iter().any(|x| x.0 == r.t), "the command line");
    let (kinds, _) = crate::bring::kinds(&s, &r.a.projects.meta);
    assert!(!kinds.iter().any(|k| hidden(k.0)), "nor offered to bring over");
    // The matrix offers their level and pan, under the group.
    let offers = r.a.matrix_offers();
    for m in &ids {
        assert!(offers.iter().any(|o| o.target.track == m.0 && o.target.what == crate::model::matrix::What::Volume));
    }
    // The sum plays: the three inputs, centred.
    let (l, rr) = r.bounce();
    assert!(rms(&l) > 0.3 && max_diff(&l, &rr) < 1e-4, "{}", rms(&l));
    assert_eq!(r.a.stacks.get(&r.t).and_then(|s| s.audio.as_ref()).map(|a| a.buffer.channels.len()), Some(3), "stacked in the lane");
    // One undo step: the track an empty audio track again, no channels; redo: all back.
    let _ = r.a.update(Message::Undo);
    assert!(r.a.audio_of(r.t).unwrap().source.is_none() && r.a.multi_of(r.t).is_none() && r.a.studio.channel_count() == 0);
    assert!(r.a.studio.is_audio_track(r.t) && !r.a.studio.is_group(r.t));
    let _ = r.a.update(Message::Redo);
    assert_eq!(r.a.multi_of(r.t), Some(g));
    assert_eq!(r.a.studio.channel_count(), 3);
}

#[test]
fn the_submixer_is_the_channels_strips_live_undoable_no_new_files() {
    let root = TempDir::new("tangents-multi-sub");
    let mut r = rig(&root);
    let _ = r.group_take();
    let ch = r.chans();
    let base = r.bounce();
    let files = r.takes();
    // A fader drag on channel 2 is heard while it moves (the engine's own strip).
    r.mix(MixMsg::Volume(Channel::Audio(ch[1].0), KnobInput::Begin));
    r.mix(MixMsg::Volume(Channel::Audio(ch[1].0), KnobInput::Drag { dy: 400.0, fine: false }));
    let db = r.a.studio.volume(Channel::Audio(ch[1].0));
    assert!(db <= crate::model::mix::DB_LOW, "dragged to the bottom: {db}");
    let down = r.bounce();
    assert!(rms(&down.0) < rms(&base.0) - 0.05, "heard before the drag ends");
    r.mix(MixMsg::Volume(Channel::Audio(ch[1].0), KnobInput::End));
    // A pan drag, live too: the third channel to the right.
    r.mix(MixMsg::Pan(Channel::Audio(ch[2].0), KnobInput::Begin));
    r.mix(MixMsg::Pan(Channel::Audio(ch[2].0), KnobInput::Drag { dy: -200.0, fine: false }));
    let p = r.a.studio.pan(Channel::Audio(ch[2].0));
    assert!(p.abs() > 0.5, "{p}");
    let (l, rr) = r.bounce();
    assert!((rms(&rr) - rms(&l)).abs() > 0.05, "one side louder: {} {}", rms(&rr), rms(&l));
    r.mix(MixMsg::Pan(Channel::Audio(ch[2].0), KnobInput::End));
    assert_eq!(r.takes(), files, "no file written by the submix");
    // Each drag one undo step.
    let _ = r.a.update(Message::Undo);
    assert!(r.a.studio.pan(Channel::Audio(ch[2].0)).abs() < 1e-6);
    let _ = r.a.update(Message::Undo);
    assert!(r.a.studio.volume(Channel::Audio(ch[1].0)).abs() < 1e-6);
    assert!(max_diff(&r.bounce().0, &base.0) < 1e-4, "as it was");
}

/// Each channel's pan (the submixer's pan row): the channel's own engine strip's pan, a bound
/// control on it (offered in the matrix), live in the bounce for that channel only, centre
/// exactly as before, one undo step a gesture, kept by a save and a reopen, carried by a copy.
#[test]
fn a_channels_pan_is_its_own_bound_undoable_kept_and_copied() {
    use crate::model::matrix::{Target, What};
    let root = TempDir::new("tangents-multi-pan");
    let mut r = rig(&root);
    let _ = r.group_take();
    let ch = r.chans();
    let first = Channel::Audio(ch[0].0);
    let base = r.bounce();
    let offers = r.a.matrix_offers();
    for m in &ch {
        assert_eq!(r.a.pan_axes(Channel::Audio(m.0)), vec![vec![Target { track: m.0, what: What::Pan }]], "the pan bead's target");
        assert!(offers.iter().any(|o| o.target.track == m.0 && o.target.what == What::Pan), "offered in the matrix");
    }
    // What the other channels make alone.
    r.sub(SubMsg::Mute(0));
    let others = r.bounce();
    let _ = r.a.update(Message::Undo);
    // The first channel hard left: the right side is the others' alone, the left has it all.
    r.mix(MixMsg::Pan(first, KnobInput::Begin));
    r.mix(MixMsg::Pan(first, KnobInput::Drag { dy: 400.0, fine: false }));
    r.mix(MixMsg::Pan(first, KnobInput::End));
    assert_eq!(r.a.studio.pan(first), -1.0);
    assert!(ch[1..].iter().all(|m| r.a.studio.pan(Channel::Audio(m.0)) == 0.0), "the others stay centred");
    let left = r.bounce();
    assert!(max_diff(&left.1, &others.1) < 1e-5, "the right: the others only");
    assert!(rms(&left.0) > rms(&others.0) + 0.05, "{} {}", rms(&left.0), rms(&others.0));
    // A double-click centres it: exactly as before.
    r.mix(MixMsg::Pan(first, KnobInput::Reset));
    let centred = r.bounce();
    assert!(max_diff(&centred.0, &base.0) == 0.0 && max_diff(&centred.1, &base.1) == 0.0, "bit-identical");
    // Each one undo step.
    let _ = r.a.update(Message::Undo);
    assert_eq!(r.a.studio.pan(first), -1.0);
    // Kept by a save and a reopen.
    r.a.projects.save(&mut r.a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(r.root.clone())));
    let mut b = Tangents::with(again, p2);
    b.read_audio_tracks();
    assert_eq!(b.studio.pan(first), -1.0);
    let wav = r.root.join("b.wav");
    b.studio.bounce(&wav).unwrap();
    let (got, _) = recording::read_wav(&wav).unwrap();
    assert!(max_diff(&got[1], &left.1) < 1e-4, "it plays as it did");
    // A copy of the group carries each channel's pan.
    let copy = r.a.duplicate_track(r.t).expect("a copy");
    let theirs: Vec<f32> = r.a.multi_of(copy).unwrap().chans.iter().map(|c| r.a.studio.pan(Channel::Audio(c.track))).collect();
    assert_eq!(theirs, vec![-1.0, 0.0, 0.0]);
    let _ = r.a.update(Message::Undo);
    let _ = r.a.update(Message::Undo);
    assert_eq!(r.a.studio.pan(first), 0.0, "the drag undone too");
}

#[test]
fn a_channels_solo_is_the_groups_own_and_the_groups_solo_is_its_sum() {
    let root = TempDir::new("tangents-multi-solo");
    let mut r = rig(&root);
    let _ = r.group_take();
    let ch = r.chans();
    let base = r.bounce();
    // Another audio track: a channel's solo leaves it alone.
    let _ = r.a.update(Message::AddAudio);
    let other = r.a.audio.iter().map(|x| x.track).find(|x| *x != r.t).unwrap();
    r.sub(SubMsg::Solo(2));
    let s = r.a.studio.engine.session_arc();
    assert!(!s.tracks.iter().any(|x| x.mixer.solo), "no engine solo");
    assert!(!soundcraft_mix::solo_mutes(&s, s.track(other).unwrap()), "the rest of the project is not silenced");
    assert_eq!(ch.iter().map(|m| s.track(*m).unwrap().mixer.mute).collect::<Vec<_>>(), vec![true, true, false], "the others in the group are");
    let solo = r.bounce();
    assert!(rms(&solo.0) < rms(&base.0) - 0.05 && rms(&solo.0) > 0.1);
    // Mute is its own, under the solo.
    r.sub(SubMsg::Solo(2));
    r.sub(SubMsg::Mute(0));
    let s = r.a.studio.engine.session_arc();
    assert_eq!(ch.iter().map(|m| s.track(*m).unwrap().mixer.mute).collect::<Vec<_>>(), vec![true, false, false]);
    // Each click one undo step.
    let _ = r.a.update(Message::Undo);
    let _ = r.a.update(Message::Undo);
    assert!(r.a.multi_of(r.t).unwrap().chans[2].solo);
    let _ = r.a.update(Message::Undo);
    assert!(max_diff(&r.bounce().0, &base.0) < 1e-4);
    // The group's own solo: its channels play, the other track does not.
    r.mix(MixMsg::Solo(Channel::Audio(r.t.0)));
    let s = r.a.studio.engine.session_arc();
    assert!(soundcraft_mix::solo_mutes(&s, s.track(other).unwrap()) && !soundcraft_mix::solo_mutes(&s, s.track(ch[0]).unwrap()));
    assert!(max_diff(&r.bounce().0, &base.0) < 1e-4, "the group soloed: all of it");
}

#[test]
fn the_folders_strip_works_on_the_sum_and_a_channels_level_is_automatable() {
    let root = TempDir::new("tangents-multi-strip");
    let mut r = rig(&root);
    let _ = r.group_take();
    let ch = r.chans();
    let base = r.bounce();
    r.mix(MixMsg::Volume(Channel::Audio(r.t.0), KnobInput::Step { dir: -6, fine: false }));
    let quieter = r.bounce();
    let k = rms(&quieter.0) / rms(&base.0);
    assert!((k - 10f32.powf(-6.0 / 20.0)).abs() < 0.01, "-6 dB on the whole: {k}");
    let _ = r.a.update(Message::Undo);
    r.mix(MixMsg::Mute(Channel::Audio(r.t.0)));
    assert!(rms(&r.bounce().0) < 1e-6, "muted: silent");
    let _ = r.a.update(Message::Undo);
    // A curve on channel 1's level, at the bottom: channel 1 silent in the bounce.
    let mut id = 0;
    r.a.edit_matrix("curve", |m| {
        id = m.add_curve();
        let pt = crate::model::shapes::Pt::new;
        m.curve_mut(id).unwrap().strokes = vec![crate::model::shapes::Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: vec![crate::model::shapes::Anchor::corner(pt(0.0, 0.0)), crate::model::shapes::Anchor::corner(pt(1.0, 0.0))],
            ..Default::default()
        }];
    });
    let target = crate::model::matrix::Target { track: ch[0].0, what: crate::model::matrix::What::Volume };
    assert_eq!(r.a.target_status(&target), None, "a target that plays");
    r.a.edit_matrix("connect", |m| {
        m.add_row(crate::model::matrix::Source::Curve { id }, vec![target]).unwrap();
    });
    let automated = r.bounce();
    assert!(rms(&automated.0) < rms(&base.0) - 0.05, "{} {}", rms(&automated.0), rms(&base.0));
}

#[test]
fn delete_and_duplicate_take_the_channels_along_in_one_step() {
    let root = TempDir::new("tangents-multi-dup");
    let mut r = rig(&root);
    let _ = r.group_take();
    // (Quieter: two of it stay under full scale, where the file would clip.)
    r.mix(MixMsg::Volume(Channel::Audio(r.t.0), KnobInput::Step { dir: -12, fine: false }));
    let base = r.bounce();
    let tracks = r.a.studio.engine.session().tracks.len();
    let copy = r.a.duplicate_track(r.t).expect("a copy");
    let g = r.a.multi_of(copy).expect("the copy is a group");
    assert_eq!(g.chans.len(), 3);
    assert!(g.chans.iter().all(|c| !r.chans().contains(&TrackId(c.track))), "channels of its own");
    let s = r.a.studio.engine.session_arc();
    assert_ne!(s.track(copy).unwrap().mixer.input, s.track(r.t).unwrap().mixer.input, "a bus of its own");
    assert_eq!(s.tracks.len(), tracks + 4);
    let doubled = r.bounce();
    assert!((rms(&doubled.0) / rms(&base.0) - 2.0).abs() < 0.02, "both play: {}", rms(&doubled.0) / rms(&base.0));
    let _ = r.a.update(Message::Undo);
    assert_eq!(r.a.studio.engine.session().tracks.len(), tracks);
    let _ = r.a.update(Message::Audio(super::super::audio::AudioMsg::Remove(r.t.0)));
    assert_eq!(r.a.studio.channel_count(), 0, "the channels went with it");
    assert!(r.a.audio.is_empty());
    let _ = r.a.update(Message::Undo);
    assert_eq!((r.a.studio.channel_count(), r.a.audio.len()), (3, 1));
}

#[test]
fn a_group_saves_its_channels_takes_into_the_project_and_reopens() {
    let root = TempDir::new("tangents-multi-save");
    let mut r = rig(&root);
    let _ = r.group_take();
    r.sub(SubMsg::Solo(1));
    let g = r.a.multi_of(r.t).unwrap();
    let base = r.bounce();
    r.a.projects.save(&mut r.a.studio).unwrap();
    // The channels' takes are copied into the project, as a take is.
    let s = r.a.studio.engine.session_arc();
    let project = r.a.projects.store.as_ref().unwrap().session_path(&r.a.projects.meta.id).parent().unwrap().to_path_buf();
    for m in r.chans() {
        let id = s.track(m).unwrap().clips()[0].source().unwrap();
        let path = s.source(id).unwrap().path.clone();
        assert!(Path::new(&path).is_relative() || Path::new(&path).starts_with(&project), "{path} in the project");
    }
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut b = Tangents::with(again, p2);
    b.read_audio_tracks();
    assert_eq!(b.multi_of(r.t), Some(g));
    assert!(b.stacks.get(&r.t).is_some_and(|s| s.audio.is_some()));
    assert_eq!(b.studio.audio_tracks().len(), 1);
    let wav = root.join("b.wav");
    b.studio.bounce(&wav).unwrap();
    let (got, _) = recording::read_wav(&wav).unwrap();
    assert!(max_diff(&got[0], &base.0) < 1e-4, "it plays as it did");
}

#[test]
fn a_group_is_one_of_the_sixteen_and_its_channels_have_a_room_of_their_own() {
    let root = TempDir::new("tangents-multi-room");
    let mut r = rig(&root);
    let _ = r.group_take();
    let mut others = Vec::new();
    while r.a.studio.track_count() < crate::studio::MAX_TRACKS {
        others.push(r.a.studio.action("audio", |s, k| s.add_audio_track(k)).unwrap());
    }
    assert!(r.a.studio.room_for_a_track().is_err(), "the 17th refused");
    assert_eq!(r.a.studio.channel_count(), 3, "the channels not counted");
    // The channels' room filled by three more groups of fifteen.
    for g in &others[..3] {
        let key = r.a.studio.gesture("fill");
        r.a.studio.regroup(&key, *g, &(0..15).collect::<Vec<_>>(), &[]).unwrap();
        r.a.studio.end_gesture();
    }
    assert_eq!(r.a.studio.channel_count(), crate::multitrack::MAX_CHANNELS);
    assert_eq!(r.a.studio.track_count(), crate::studio::MAX_TRACKS, "still sixteen");
    // Another track's picks: refused, with a word why; its take too.
    let t = others[3];
    r.a.rec.open = Some(t);
    r.a.record(RecMsg::Multi(t.0));
    r.a.record(RecMsg::Pick(t.0, 2));
    assert!(r.a.rec_of(t).picks & 0b100 == 0, "the pick refused");
    assert!(r.a.rec.note.as_deref().is_some_and(|n| n.contains("no room for more channels")), "{:?}", r.a.rec.note);
    r.a.rec.note = None;
    assert!(r.a.start_take(t).is_err_and(|e| e.contains("channels")));
    assert!(r.a.rec.take.is_none());
    // The group itself can record its own inputs again.
    let _ = r.take();
    assert_eq!(r.a.studio.channel_count(), crate::multitrack::MAX_CHANNELS);
}

#[test]
fn multitrack_off_records_as_before_and_a_plain_take_ends_a_group() {
    let root = TempDir::new("tangents-multi-off");
    let mut r = rig(&root);
    r.a.record(RecMsg::Multi(r.t.0));
    r.a.record(RecMsg::Multi(r.t.0));
    let start = r.take();
    assert!(r.a.multi_of(r.t).is_none() && r.a.stacks.is_empty() && r.a.studio.channel_count() == 0);
    let a = r.a.audio_of(r.t).unwrap();
    let src = r.a.studio.engine.session().pool.get(a.source.unwrap()).cloned().unwrap();
    assert_eq!(src.frames() as i64, 2 * r.bar);
    assert!((src.buffer.channels[0][0] - tone(0, start)).abs() < 1e-6, "input 1 alone, as ever");
    // A group, re-recorded with other picks: a kept input's channel keeps its strip.
    let _ = r.group_take();
    let first = r.chans()[0];
    r.mix(MixMsg::Volume(Channel::Audio(first.0), KnobInput::Step { dir: -3, fine: false }));
    r.a.record(RecMsg::Pick(r.t.0, 1));
    r.a.record(RecMsg::Pick(r.t.0, 2));
    let _ = r.take();
    let g = r.a.multi_of(r.t).unwrap();
    assert_eq!(g.chans.iter().map(|c| c.input).collect::<Vec<_>>(), vec![0, 2, 3]);
    assert_eq!(g.chans[0].track, first.0, "input 1's channel kept");
    assert!((r.a.studio.volume(Channel::Audio(first.0)) + 3.0).abs() < 1e-4, "with its level");
    assert_eq!(r.a.studio.channel_count(), 3);
    // A plain take over the group ends it.
    r.a.record(RecMsg::Multi(r.t.0));
    let _ = r.take();
    assert!(r.a.multi_of(r.t).is_none() && r.a.studio.channel_count() == 0 && !r.a.studio.is_group(r.t));
    assert!(r.a.audio_of(r.t).unwrap().source.is_some());
    // Nothing picked: no take, a word why.
    r.a.record(RecMsg::Multi(r.t.0));
    for i in 0..4 {
        if r.a.rec_of(r.t).picks & (1 << i) != 0 {
            r.a.record(RecMsg::Pick(r.t.0, i));
        }
    }
    assert!(r.a.rec.take.is_none());
    assert_eq!(r.a.start_take(r.t), Err("pick the input channels to record".to_string()));
}

#[test]
fn the_groups_playback_settings_apply_to_every_channel_alike() {
    let root = TempDir::new("tangents-multi-alike");
    let mut r = rig(&root);
    let _ = r.group_take();
    let t = r.t.0;
    assert!(r.chans().iter().all(|m| r.a.studio.keeps_pitch(*m)), "the take keeps its pitch: each channel");
    let a = r.a.studio.audio_track(r.t).unwrap();
    assert!(r.a.studio.loop_spec(&a).is_some());
    let _ = r.a.update(Message::Audio(super::super::audio::AudioMsg::SetMode(t, crate::model::audio::Mode::OneShot)));
    let _ = r.a.update(Message::Audio(super::super::audio::AudioMsg::Pitch(t, 2.0)));
    let _ = r.a.update(Message::Audio(super::super::audio::AudioMsg::Stretch(t, KnobInput::Step { dir: 5, fine: false })));
    let s = r.a.studio.engine.session_arc();
    let clips: Vec<Vec<(i64, i64, u64)>> =
        r.chans().iter().map(|m| s.track(*m).unwrap().clips().iter().map(|c| (c.start, c.length, c.stretch.to_bits())).collect()).collect();
    assert!(clips.iter().all(|c| *c == clips[0] && !c.is_empty()), "laid out alike: {clips:?}");
    let grains: Vec<_> = r.chans().iter().map(|m| r.a.studio.grain_of(*m)).collect();
    assert!(grains[0].is_some() && grains.iter().all(|g| *g == grains[0]), "stretched alike");
    assert_eq!(r.a.studio.stretched_one_shots().len(), 3, "each channel stretches");
    // Stopped: every channel.
    r.mix(MixMsg::PlayStop(Channel::Audio(t)));
    let st = r.a.studio.stopped_sounding();
    assert!(r.chans().iter().all(|m| st.contains(m)));
}

#[test]
fn tg_chop_on_a_group_chops_its_sum() {
    let root = TempDir::new("tangents-multi-chop");
    let mut r = rig(&root);
    let _ = r.group_take();
    let base = r.bounce();
    let ch = Channel::Audio(r.t.0);
    r.mix(MixMsg::Tab(ch));
    r.mix(MixMsg::AddFx(soundcraft_dsp::plugins::chop::CHOP_INFO.id.to_string()));
    let slot = r.a.studio.effects(ch).iter().find(|f| f.plugin == "tg-chop").map(|f| f.slot).expect("on the group's strip");
    let neutral = r.bounce();
    assert!(max_diff(&neutral.0, &base.0) < 1e-4, "at rest it passes the sum untouched");
    r.a.studio.action("tg-chop", |s, k| s.set_fx_param(k, ch, slot, "repeat", -0.9)).unwrap();
    let chopped = r.bounce();
    assert!(max_diff(&chopped.0, &base.0) > 0.01, "a repeat changes it");
    // Every channel is in what it repeats: muting any one changes the chopped sound.
    for i in 0..3 {
        r.sub(SubMsg::Mute(i));
        assert!(max_diff(&r.bounce().0, &chopped.0) > 0.01, "channel {i} heard through the chop");
        let _ = r.a.update(Message::Undo);
    }
    r.a.projects.save(&mut r.a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut b = Tangents::with(again, p2);
    b.read_audio_tracks();
    let wav = root.join("b.wav");
    b.studio.bounce(&wav).unwrap();
    let (got, _) = recording::read_wav(&wav).unwrap();
    assert!(max_diff(&got[0], &chopped.0) < 1e-4, "reopened, chopped alike");
    let _ = r.a.update(Message::Undo);
    assert!(max_diff(&r.bounce().0, &neutral.0) < 1e-4, "undo: at rest again");
}

#[test]
fn the_lane_shows_the_channels_as_they_come_in() {
    let root = TempDir::new("tangents-multi-live");
    let mut r = rig(&root);
    r.a.record(RecMsg::Multi(r.t.0));
    let start = r.a.rec.take.as_ref().unwrap().start;
    let from = r.a.rec.fake_clock.unwrap().0;
    r.feed(from, start + r.bar / 2);
    let live = r.a.live_stack(r.t).expect("live");
    assert_eq!(live.len(), 2);
    let first = live[0].first().unwrap().0;
    let bar_ticks = r.a.studio.ticks_per_bar();
    let (ls, le) = r.a.studio.loop_range();
    let origin = r.a.studio.samples_at(ls);
    let want = r.a.studio.ticks_at(crate::multitrack::arranged(start, origin, (ls, le - ls)));
    assert!((first - want).abs() <= bar_ticks / 100, "from the take's first bar: {first} vs {want}");
    assert!(live[1].iter().all(|p| p.2 > live[0].iter().map(|q| q.2).fold(0.0, f32::max) - 0.06), "the second input louder");
    let _ = r.a.rec_escape();
    assert!(r.a.live_stack(r.t).is_none());
}

#[test]
fn a_session_unrolls_a_group_as_one_track_that_plays_as_it_did() {
    use crate::model::unroll::{Ev, Event};
    let root = TempDir::new("tangents-multi-unroll");
    let mut r = rig(&root);
    let _ = r.group_take();
    r.sub(SubMsg::Solo(0));
    r.mix(MixMsg::Solo(Channel::Audio(r.t.0)));
    let (start, end) = r.a.studio.loop_range();
    let frames = u64::try_from(end - start).unwrap();
    let mut events = vec![Event { f: 0, ev: Ev::Start { pos: start } }];
    for (t, m, s) in r.a.mute_state() {
        events.push(Event { f: 0, ev: Ev::Mute { track: t, on: m } });
        if s {
            events.push(Event { f: 0, ev: Ev::Solo { track: t, on: true } });
        }
    }
    let meta = crate::model::sessions::SessionMeta {
        format: 1,
        id: "s".into(),
        project: r.a.projects.meta.id.clone(),
        name: "session 1".into(),
        number: 1,
        created: 0,
        start_step: None,
        rate: r.rate,
        frames,
        seconds: frames as f64 / f64::from(r.rate),
        bars: 2.0,
        bpm: r.a.studio.bpm(),
        beats_per_bar: 4,
        loop_bars: r.a.studio.bars(),
        passes: 1,
        edited: false,
        complete: true,
        recovered: false,
        dropped: 0,
        latency_ms: None,
        mastering: None,
        summary: Default::default(),
    };
    let (arr, am) = crate::app::unroll::unroll(&r.a, &meta, &events);
    let ids = r.chans();
    assert!(am.tracks.iter().any(|x| x.id == r.t.0 && x.kind == "audio" && x.clips > 0), "the group, one audio track");
    assert!(!am.tracks.iter().any(|x| ids.iter().any(|m| m.0 == x.id)), "its channels not listed");
    // It plays: the soloed channel alone, as it was heard.
    let played = r.bounce();
    let mut rr = soundcraft_mix::RangeRender::new(&arr, None, soundcraft_time::Range::new(0, i64::try_from(frames).unwrap()), 1024);
    let mut out = Vec::new();
    while let Some((c, n)) = rr.next_block(&arr) {
        out.extend_from_slice(&c[0][..n]);
    }
    assert!((rms(&out) - rms(&played.0)).abs() < 0.02, "{} vs {}", rms(&out), rms(&played.0));
}
