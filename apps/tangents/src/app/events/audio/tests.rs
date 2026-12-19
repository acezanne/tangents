use super::super::EventsMsg;
use super::*;
use crate::app::Message;
use crate::app::projects::Projects;
use crate::model::project::Store;
use crate::tempdir::TempDir;
use crate::ui::scope_lane::LaneInput;
use soundcraft_playback::record::Recorder;

/// Seconds a chunk of input stands for (a worker's round).
const CHUNK: f64 = 0.02;

struct Rig {
    a: Tangents,
    rate: u32,
    dir: PathBuf,
    _root: TempDir,
}

/// An app on a project of its own, stopped, on a detached stereo input at `rate`, an input
/// chosen, audio in switched on, the worker's rounds the tick's, the wall clock made up.
fn rig(rate: u32) -> Rig {
    let root = TempDir::new("tangents-events-audio");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a.look.prefs.auto_automate_off = true;
    a.devices.cfg.input = Some("test input".into());
    a.use_recorder(Recorder::detached(rate, 2));
    let dir = root.to_path_buf().join("ev");
    a.events.audio.dir = Some(dir.clone());
    a.events.audio.inline = true;
    a.events.fake_secs = Some(0.0);
    a.events_tick();
    assert!(!a.events.audio.listening, "off by default: not tapped");
    let _ = a.update(Message::Events(EventsMsg::Toggle(Cat::Audio.index())));
    a.events_tick();
    assert!(a.events.audio.listening);
    Rig { a, rate, dir, _root: root }
}

impl Rig {
    /// `secs` of input, each frame `f(t)` (left, right) at `t` seconds from now, chunk by
    /// chunk, the wall clock with it.
    fn feed(&mut self, secs: f64, f: impl Fn(f64) -> (f32, f32)) {
        let n = (secs / CHUNK).round() as usize;
        let per = (CHUNK * f64::from(self.rate)).round() as usize;
        for c in 0..n {
            let mut data = Vec::with_capacity(per * 2);
            for i in 0..per {
                let (l, r) = f((c * per + i) as f64 / f64::from(self.rate));
                data.extend([l, r]);
            }
            if let Some(rec) = &self.a.rec.recorder {
                rec.feed(&data, 0);
            }
            let s = self.a.events.fake_secs.unwrap_or(0.0);
            self.a.events.fake_secs = Some(s + CHUNK);
            self.a.events_tick();
        }
    }

    /// Silence, a burst (a steady -10 dB tone) of `burst` seconds, `after` seconds of silence.
    fn burst(&mut self, before: f64, burst: f64, after: f64) {
        self.feed(before + burst + after, |t| if t >= before && t < before + burst { (0.3, -0.3) } else { (0.0, 0.0) });
    }

    fn files(&self) -> Vec<PathBuf> {
        std::fs::read_dir(&self.dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default()
    }

    fn pick(&mut self, from: f64, to: f64) {
        let o = self.a.events.cap.origin;
        let _ = self.a.update(Message::Events(EventsMsg::Lane(LaneInput::Pick { a: from - o + 0.1, b: to - o - 0.1, bars: false })));
        let _ = self.a.update(Message::Events(EventsMsg::Lane(LaneInput::Release)));
        let r = self.a.events.region.expect("a loop");
        assert!((r.from - from).abs() < 1e-6 && (r.to - to).abs() < 1e-6, "{r:?}");
    }

    fn undo_len(&self) -> usize {
        self.a.studio.engine.undo_history().len()
    }
}

/// The first sample louder than 0.1 in `c`.
fn onset(c: &[f32]) -> Option<usize> {
    c.iter().position(|x| x.abs() > 0.1)
}

#[test]
fn silence_keeps_nothing_and_a_burst_becomes_one_segment_with_its_pre_roll() {
    let mut r = rig(48_000);
    r.feed(3.0, |_| (0.001, 0.001));
    assert!(r.a.events.mem.audio.segs.is_empty(), "-60 dB: below the threshold");
    assert!(r.files().is_empty());
    let t0 = r.a.events.fake_secs.unwrap();
    r.burst(0.5, 0.4, 2.0);
    let segs = &r.a.events.mem.audio.segs;
    assert_eq!(segs.len(), 1, "one segment");
    let k = &segs[0];
    assert!(k.seg.done, "the hold ran out");
    let (chs, rate) = recording::read_wav(&k.seg.file).expect("its file");
    assert_eq!((rate, chs.len()), (48_000, 1), "channel 1 by default");
    // ~100 ms of what came before (to a block of the gate's).
    let pre = onset(&chs[0]).expect("the burst") as f64 / 48_000.0;
    assert!((0.1..0.1 + 256.0 / 48_000.0 + 1e-9).contains(&pre), "pre-roll {pre}");
    // Its length: the burst and the hold (to a block).
    let secs = chs[0].len() as f64 / 48_000.0;
    assert!((secs - (pre + 0.4 + 1.5)).abs() < 0.02, "{secs}");
    assert_eq!(chs[0].len(), k.seg.frames);
    // Where it lies: the capture beat at its first frame (120 bpm: two beats a second).
    let began = t0 + 0.5 - pre;
    let at0 = r.a.events.mem.audio.segs[0].at;
    let r0 = r.a.events_beat() - (r.a.events.fake_secs.unwrap() - began) * 2.0;
    assert!((at0 - r0).abs() < 2e-3, "{at0} vs {r0}");
    assert!(!r.a.events.body.audio.is_empty(), "drawn");
}

#[test]
fn a_loop_of_audio_becomes_a_new_track_at_its_place_and_length_in_one_undo_step() {
    // The input at 44.1 kHz, the session at its own rate: the file keeps the input's.
    let mut r = rig(44_100);
    r.feed(1.0, |_| (0.0, 0.0));
    r.burst(0.3, 0.5, 2.0);
    let k = r.a.events.mem.audio.segs[0].clone();
    let (seg, _) = recording::read_wav(&k.seg.file).unwrap();
    let from = (k.at / 4.0).floor() * 4.0;
    r.pick(from, from + 8.0);
    let tracks = r.a.studio.audio_tracks().len();
    let undo = r.undo_len();
    let words: Vec<String> = r.a.events_menu_items().into_iter().map(|i| i.label).collect();
    assert_eq!(words, vec!["audio → new track".to_string()], "no audio track to replace in yet");
    // One way to apply it: ✓ applies it at once, no menu.
    let _ = r.a.update(Message::Events(EventsMsg::Apply));
    assert!(!r.a.events.menu);
    assert_eq!(r.undo_len(), undo + 1, "one undo step: {:?}", r.a.status);
    let all = r.a.studio.audio_tracks();
    assert_eq!(all.len(), tracks + 1);
    let t = all.first().unwrap();
    assert!((t.layout.bars - 2.0).abs() < 1e-9, "the loop's two bars: {:?}", t.layout);
    let placed = std::fs::read_dir(r.a.takes_dir()).unwrap().flatten().map(|e| e.path()).find(|p| p.to_string_lossy().contains("events-")).expect("copied into the takes");
    let (chs, rate) = recording::read_wav(&placed).unwrap();
    assert_eq!(rate, 44_100);
    assert_eq!(chs[0].len(), (4.0 * 44_100.0) as usize, "eight beats at 120 bpm");
    let want = (k.at - from) / 2.0 + onset(&seg[0]).unwrap() as f64 / 44_100.0;
    let got = onset(&chs[0]).unwrap() as f64 / 44_100.0;
    assert!((got - want).abs() < 1e-3, "{got} vs {want}");
    // The temporary files' going does not touch it.
    let _ = r.a.update(Message::Events(EventsMsg::Toggle(Cat::Audio.index())));
    assert!(r.files().is_empty() && placed.exists());
    let _ = r.a.update(Message::Undo);
    assert_eq!(r.a.studio.audio_tracks().len(), tracks, "undone");
}

#[test]
fn a_loop_of_audio_replaces_an_audio_tracks_loop() {
    let mut r = rig(48_000);
    let _ = r.a.update(Message::AddAudio);
    let t = r.a.studio.audio_tracks()[0].track;
    assert!(r.a.studio.audio_tracks()[0].source.is_none());
    r.burst(0.2, 0.3, 2.0);
    let from = (r.a.events.mem.audio.segs[0].at / 4.0).floor() * 4.0;
    r.pick(from, from + 4.0);
    let _ = r.a.update(Message::Events(EventsMsg::Apply));
    let words: Vec<String> = r.a.events_menu_items().into_iter().map(|i| i.label).collect();
    assert!(words.contains(&"audio → replace in audio".to_string()), "{words:?}");
    let undo = r.undo_len();
    let _ = r.a.update(Message::Events(EventsMsg::AudioReplace(t.0)));
    assert_eq!(r.undo_len(), undo + 1);
    let a = r.a.studio.audio_tracks();
    assert_eq!(a.len(), 1, "no new track");
    assert!(a[0].source.is_some() && (a[0].layout.bars - 1.0).abs() < 1e-9, "{:?}", a[0].layout);
    let _ = r.a.update(Message::Undo);
    assert!(r.a.studio.audio_tracks()[0].source.is_none(), "undone");
}

#[test]
fn one_and_two_separate_make_two_tracks_one_per_channel() {
    let mut r = rig(48_000);
    let _ = r.a.update(Message::Events(EventsMsg::Chans(Chans::Separate)));
    r.feed(2.5, |t| if (0.3..0.6).contains(&t) { (0.5, 0.2) } else { (0.0, 0.0) });
    let k = r.a.events.mem.audio.segs[0].clone();
    assert_eq!(k.seg.channels, 2);
    let from = (k.at / 4.0).floor() * 4.0;
    r.pick(from, from + 8.0);
    let undo = r.undo_len();
    let _ = r.a.update(Message::Events(EventsMsg::Apply));
    let _ = r.a.update(Message::Events(EventsMsg::AudioNew));
    assert_eq!(r.undo_len(), undo + 1, "both in one step");
    assert_eq!(r.a.studio.audio_tracks().len(), 2);
    let mut peaks: Vec<f32> = std::fs::read_dir(r.a.takes_dir())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().contains("events-"))
        .map(|p| {
            let (c, _) = recording::read_wav(&p).unwrap();
            assert_eq!(c.len(), 1, "mono each");
            c[0].iter().fold(0.0f32, |m, x| m.max(x.abs()))
        })
        .collect();
    peaks.sort_by(f32::total_cmp);
    assert_eq!(peaks, vec![0.2, 0.5]);
}

#[test]
fn expired_segments_and_a_category_switched_off_remove_their_files_and_off_taps_nothing() {
    let mut r = rig(48_000);
    r.burst(0.2, 0.3, 2.0);
    r.burst(0.2, 0.3, 2.0);
    assert_eq!(r.files().len(), 2);
    let bytes = r.a.events.mem.audio.bytes();
    eprintln!("events audio: two segments, {bytes} bytes; the cap {} s of up to two channels", ea::MAX_SECS);
    // Ten minutes on: the first went, its file with it.
    let s = r.a.events.fake_secs.unwrap();
    r.a.events.fake_secs = Some(s + 600.0 - 2.5);
    r.a.events_tick();
    assert_eq!((r.a.events.mem.audio.segs.len(), r.files().len()), (1, 1));
    // Off: everything let go, the input not tapped.
    let _ = r.a.update(Message::Events(EventsMsg::Toggle(Cat::Audio.index())));
    r.a.events_tick();
    assert!(r.files().is_empty() && r.a.events.mem.audio.segs.is_empty());
    let tap = r.a.rec.recorder.as_ref().unwrap().tap();
    assert!(!tap.is_on() && !r.a.events.audio.listening);
    r.burst(0.1, 0.5, 0.2);
    assert_eq!(tap.pop_with(usize::MAX, |_, _| ()), 0, "not even copied");
    assert!(r.a.events.mem.audio.segs.is_empty());
    // The stale sweep: a leftover goes at the next start.
    std::fs::create_dir_all(&r.dir).unwrap();
    std::fs::write(r.dir.join("in-1-1.wav"), b"x").unwrap();
    r.a.events.audio.swept = false;
    r.a.events_tick();
    assert!(r.files().is_empty());
}

#[test]
fn listening_while_idle_makes_nothing_new_to_show_and_asks_for_no_frames() {
    let mut r = rig(48_000);
    r.a.events_refresh();
    let shown = r.a.events.shown;
    let t0 = Instant::now();
    r.feed(2.0, |_| (0.0, 0.0));
    let per = t0.elapsed() / (2.0 / CHUNK) as u32;
    eprintln!("events audio listening, silent: {per:?} a tick with the worker's round ({STEP_MS} ms of input)");
    assert_eq!(r.a.events.shown, shown, "nothing new: nothing made again");
    assert!(r.a.frame_reasons().is_empty(), "{:?}", r.a.frame_reasons());
}

#[test]
fn a_take_recording_through_the_input_pauses_the_tap_and_is_itself_unaffected() {
    let mut r = rig(48_000);
    let _ = r.a.update(Message::AddAudio);
    let t = r.a.studio.audio_tracks()[0].track;
    let bar = r.a.studio.samples_at(r.a.studio.ticks_per_bar());
    let origin = r.a.studio.samples_at(r.a.studio.loop_range().0);
    r.a.rec.fake_clock = Some((origin + bar / 2, 1_000_000_000));
    let _ = r.a.update(Message::Rec(crate::app::record::RecMsg::Toggle(t.0)));
    assert!(r.a.rec.take.is_some(), "{:?}", r.a.rec.note);
    r.a.events_tick();
    assert!(!r.a.events.audio.listening, "paused while the take records");
    r.burst(0.1, 0.5, 0.2);
    assert!(r.a.events.mem.audio.segs.is_empty(), "nothing kept meanwhile");
    let taken = r.a.rec.recorder.as_ref().unwrap().take_started();
    assert!(taken.is_some(), "the take got the input");
    r.a.rec_lane_fail("done");
    r.a.events_tick();
    assert!(r.a.events.audio.listening, "back after");
}
