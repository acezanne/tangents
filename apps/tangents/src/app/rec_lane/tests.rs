use super::*;
use crate::app::projects::Projects;
use crate::app::record::RecMsg;
use crate::model::audio::Mode;
use crate::model::project::Store;
use crate::tempdir::TempDir;
use soundcraft_playback::record::Recorder;

const T0: u64 = 1_000_000_000;

struct Rig {
    a: Tangents,
    t: TrackId,
    rate: u32,
    /// A bar's samples.
    bar: i64,
    _root: TempDir,
}

/// An app on a project in a folder of its own with an empty audio track on a detached stereo
/// input, the free clock made up and heard half a bar in (so nothing plays).
fn rig() -> Rig {
    let root = TempDir::new("tangents-rec-lane");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::AddAudio);
    let t = a.audio.first().map(|x| x.track).unwrap();
    let rate = a.studio.engine.session().sample_rate.hz();
    a.use_recorder(Recorder::detached(rate, 2));
    let bar = a.studio.samples_at(a.studio.ticks_per_bar());
    let origin = a.studio.samples_at(a.studio.loop_range().0);
    a.rec.fake_clock = Some((origin + bar / 2, T0));
    Rig { a, t, rate, bar, _root: root }
}

impl Rig {
    fn ns(&self, p: i64) -> u64 {
        let (h, at) = self.a.rec.fake_clock.unwrap();
        (at as i64 + (p - h) * 1_000_000_000 / i64::from(self.rate)) as u64
    }

    /// The input's samples up to free-clock `to` (a steady level), the clock there, a tick.
    fn feed(&mut self, to: i64) {
        let mut p = self.a.rec.fake_clock.unwrap().0;
        while p < to {
            let n = (to - p).min(4096);
            let data = vec![0.25f32; 2 * n as usize];
            self.a.rec.recorder.as_ref().unwrap().feed(&data, self.ns(p));
            p += n;
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let ns = self.ns(to);
        self.a.rec.fake_clock = Some((to, ns));
        self.a.rec_tick();
    }

    fn lane(&self) -> &RecLane {
        self.a.rec.lane.as_ref().expect("a lane")
    }

    /// The rec button: a take starts at once. Its start on the free clock.
    fn start(&mut self) -> i64 {
        let _ = self.a.update(Message::Rec(RecMsg::Toggle(self.t.0)));
        assert!(self.a.rec.lane.as_ref().is_some_and(RecLane::capturing), "{:?}", self.a.rec.note);
        self.a.rec.take.as_ref().unwrap().start
    }

    /// A take of two bars and three quarters, stopped by space: in and picked.
    fn take(&mut self) {
        let start = self.start();
        self.feed(start + 2 * self.bar + self.bar * 3 / 4);
        assert!(self.a.rec_space());
        self.a.rec_tick();
        assert_eq!(self.lane().stage, Stage::Picking, "{:?}", self.a.status);
    }

    fn source(&self) -> Option<soundcraft_engine::model::SourceId> {
        self.a.audio_of(self.t).and_then(|a| a.source)
    }

    fn undo_len(&self) -> usize {
        self.a.studio.engine.undo_history().len()
    }

    fn status(&self) -> String {
        self.a.status.as_ref().map(|s| s.0.clone()).unwrap_or_default()
    }
}

#[test]
fn an_audio_take_mutes_the_track_records_at_once_and_its_whole_bars_are_kept_in_one_step() {
    let mut r = rig();
    let undo = r.undo_len();
    let start = r.start();
    assert!(r.a.studio.stopped(r.t), "the track's content muted while it records");
    assert!(r.lane().rolling(std::time::Instant::now()).is_some(), "ROLLING while it records");
    assert!(r.a.rec.take.as_ref().unwrap().stopping.is_none(), "no count-in");
    // The lane draws the take as it comes in, all of it always across.
    r.feed(start + r.bar);
    let first = r.lane().cap.span();
    assert_eq!(first.0, -2.0, "from the bar line before the take");
    assert!((first.1 - 4.0).abs() < 0.05, "{first:?}");
    assert!(!r.lane().wave.is_empty());
    r.feed(start + 2 * r.bar + r.bar * 3 / 4);
    let span = r.lane().cap.span();
    assert!((span.1 - 11.0).abs() < 0.05 && span.0 == first.0, "{span:?}");
    // The axis eases to it.
    r.a.rec_lane_tick();
    assert!(r.lane().span.1 > 0.0);
    // Space: the whole bars played (song bars 2 and 3) picked and heard at once.
    assert!(r.a.rec_space());
    r.a.rec_tick();
    assert!(r.lane().rolling(std::time::Instant::now()).is_none(), "and gone once stopped");
    let reg = r.lane().region.unwrap();
    assert_eq!((reg.from, reg.to, reg.unit), (2.0, 10.0, 4.0));
    assert!(!r.a.studio.stopped(r.t), "heard");
    let a = r.a.audio_of(r.t).unwrap();
    assert!(a.source.is_some() && a.layout.mode == Mode::Loop && (a.layout.bars - 2.0).abs() < 1e-9, "{:?}", a.layout);
    assert_eq!(r.undo_len(), undo + 1);
    // The rec button again keeps it.
    let _ = r.a.update(Message::Rec(RecMsg::Toggle(r.t.0)));
    assert!(r.a.rec.lane.is_none() && r.a.rec.open.is_none());
    assert_eq!(r.status(), "kept 2 bars");
    assert_eq!(r.undo_len(), undo + 1, "one undo step");
    let src = r.a.studio.engine.session().pool.get(r.source().unwrap()).cloned().unwrap();
    assert_eq!(src.frames() as i64, 2 * r.bar);
    let _ = r.a.update(Message::Undo);
    assert!(r.source().is_none());
}

#[test]
fn cancel_puts_the_track_back_and_an_undo_of_the_preview_throws_the_take_away() {
    let mut r = rig();
    r.take();
    r.a.rec_lane_keep();
    let (first, undo) = (r.source(), r.undo_len());
    assert!(first.is_some());
    // A second take, heard in place of the first; ✕ puts the first back, playing.
    r.take();
    assert_ne!(r.source(), first);
    let _ = r.a.update(Message::RecLane(RecLaneMsg::Discard));
    assert_eq!((r.source(), r.undo_len()), (first, undo));
    assert!(r.a.rec.lane.is_none() && !r.a.studio.stopped(r.t));
    assert_eq!(r.status(), "take thrown away");
    // Esc while it records: thrown away too.
    r.start();
    assert!(r.a.rec_escape());
    assert!(r.a.rec.take.is_none() && r.a.rec.lane.is_none() && !r.a.studio.stopped(r.t));
    // Picked, then undone: thrown away.
    r.take();
    let _ = r.a.update(Message::Undo);
    r.a.rec_lane_tick();
    assert!(r.a.rec.lane.is_none());
    assert_eq!((r.status().as_str(), r.source()), ("take undone", first));
    // Picked, then another edit: kept as it is.
    r.take();
    let picked = r.source();
    let t = r.t;
    r.a.studio.action("mute", |s, k| s.set_mute(k, t, true)).unwrap();
    r.a.rec_lane_tick();
    assert!(r.a.rec.lane.is_none());
    assert_eq!((r.status().as_str(), r.source()), ("take kept", picked));
}

#[test]
fn a_press_in_the_lane_while_it_records_stops_it_and_picks_there() {
    let mut r = rig();
    let start = r.start();
    r.feed(start + 2 * r.bar + r.bar * 3 / 4);
    // Lower half: the bar pressed (song bar 3).
    r.a.rec_lane_msg(RecLaneMsg::Lane(LaneInput::Pick { a: 6.5, b: 6.5, bars: true }));
    assert!(r.a.rec.take.as_ref().is_some_and(|k| k.stopping.is_some()), "stopped");
    r.a.rec_tick();
    let reg = r.lane().region.unwrap();
    assert_eq!((reg.from, reg.to), (6.0, 10.0));
    assert!((r.a.audio_of(r.t).unwrap().layout.bars - 1.0).abs() < 1e-9);
    // Upper half: beats; heard when the pointer lets go, still one step.
    let undo = r.a.studio.engine.undo_history().len();
    r.a.rec_lane_msg(RecLaneMsg::Lane(LaneInput::Pick { a: 3.2, b: 4.5, bars: false }));
    assert!((r.a.audio_of(r.t).unwrap().layout.bars - 1.0).abs() < 1e-9, "not yet");
    r.a.rec_lane_msg(RecLaneMsg::Lane(LaneInput::Release));
    let reg = r.lane().region.unwrap();
    assert_eq!((reg.from, reg.to), (3.0, 5.0));
    assert!((r.a.audio_of(r.t).unwrap().layout.bars - 0.5).abs() < 1e-9, "{:?}", r.a.audio_of(r.t).unwrap().layout);
    assert_eq!(r.a.studio.engine.undo_history().len(), undo);
    // The body dragged a beat on.
    r.a.rec_lane_msg(RecLaneMsg::Lane(LaneInput::Grip { grip: aa::Grip::Body, to: 1.0, free: false }));
    r.a.rec_lane_msg(RecLaneMsg::Lane(LaneInput::Release));
    let reg = r.lane().region.unwrap();
    assert_eq!((reg.from, reg.to), (4.0, 6.0));
    assert!(r.a.rec_lane_enter());
    assert_eq!(r.status(), "kept 2 beats");
}

/// The lane's drawn peaks: how many, and the loudest.
fn drawn(r: &Rig) -> (usize, f32) {
    let w = &r.lane().wave;
    (w.len(), w.iter().fold(0.0f32, |a, p| a.max(p.1)))
}

/// Records a bar of a new take on the rig's track and checks that the lane draws it as it
/// comes in (not only once it is stopped).
fn second_take_draws_live(r: &mut Rig, what: &str) {
    // The arrangement played on a while (a two-bar loop wrapping) before the take.
    let (h, _) = r.a.rec.fake_clock.unwrap();
    let to = h + 37 * r.bar + r.bar / 3;
    r.feed(to);
    let start = r.start();
    r.feed(start + r.bar / 2);
    let (n0, _) = drawn(r);
    r.feed(start + r.bar);
    let (n1, peak) = drawn(r);
    assert!(n1 > n0 && peak > 0.1, "{what}: the lane draws the take as it comes in ({n0} → {n1}, peak {peak})");
}

#[test]
fn a_second_take_on_a_track_with_audio_draws_as_it_comes_in() {
    let mut r = rig();
    r.take();
    r.a.rec_lane_keep();
    assert!(r.source().is_some());
    second_take_draws_live(&mut r, "after a kept take");
    // Thrown away while it records, then again.
    assert!(r.a.rec_escape());
    second_take_draws_live(&mut r, "after a cancelled take");
    assert!(r.a.rec_space());
    r.a.rec_tick();
    r.a.rec_lane_keep();
    // A kept take undone, then again.
    let _ = r.a.update(Message::Undo);
    second_take_draws_live(&mut r, "after an undone take");
}

/// The rig's app on a driven player (the app's own clock, no made-up one), as a device plays it.
fn driven(r: &mut Rig) -> soundcraft_playback::Driver {
    r.a.rec.fake_clock = None;
    let (player, driver) = soundcraft_playback::Player::driven(r.a.studio.engine.session_arc());
    crate::app::scoped::Scoped::set_main(&mut r.a.player, player);
    driver
}

/// `frames` of playback rendered, the input fed alongside (a steady level), the app ticking.
fn run(r: &mut Rig, driver: &mut soundcraft_playback::Driver, frames: i64) {
    let mut n = 0;
    while n < frames {
        driver.render(512);
        r.a.rec.recorder.as_ref().unwrap().feed(&[0.25f32; 1024], soundcraft_playback::clock::now_ns());
        n += 512;
        r.a.rec_tick();
    }
}

/// The rec button on a driven rig: the take records from where playback is (or starts again)
/// and the lane draws it as it comes in.
fn records_live(r: &mut Rig, driver: &mut soundcraft_playback::Driver, what: &str) {
    let _ = r.a.update(Message::Rec(RecMsg::Toggle(r.t.0)));
    assert!(r.a.rec.lane.as_ref().is_some_and(RecLane::capturing), "{what}: {:?}", r.a.rec.note);
    let start = r.a.rec.take.as_ref().unwrap().start;
    let now = r.a.player.free_position();
    assert!((start - now).abs() < r.bar / 8, "{what}: the take starts where playback is ({start}, {now})");
    let half = r.bar / 2;
    run(r, driver, half);
    let (n0, _) = drawn(r);
    run(r, driver, half);
    let (n1, peak) = drawn(r);
    assert!(n1 > n0 && n0 > 0 && peak > 0.1, "{what}: the lane draws the take as it comes in ({n0} → {n1}, peak {peak})");
    assert!((r.lane().cap.end() - 4.0).abs() < 0.3, "{what}: a bar in: {}", r.lane().cap.end());
}

#[test]
fn a_second_take_from_a_stopped_transport_draws_as_it_comes_in() {
    let mut r = rig();
    let mut driver = driven(&mut r);
    // A first take from the start (the transport stopped), two bars and a bit, kept.
    records_live(&mut r, &mut driver, "first take");
    let more = r.bar + r.bar / 3;
    run(&mut r, &mut driver, more);
    assert!(r.a.rec_space());
    std::thread::sleep(crate::app::record::TAIL);
    run(&mut r, &mut driver, 512);
    assert_eq!(r.lane().stage, Stage::Picking, "{:?}", r.a.status);
    r.a.rec_lane_keep();
    assert!(r.source().is_some() && r.a.rec.lane.is_none());
    // Played on through the arrangement's wraps, stopped mid-way: the free clock stands far
    // past where playback starts again.
    let (s, e) = r.a.studio.loop_range();
    run(&mut r, &mut driver, 3 * (e - s));
    r.a.toggle_play();
    driver.render(512);
    assert!(!r.a.player.is_playing() && r.a.player.free_position() > e);
    // The second take, on the track with the first's audio: playback starts again with it.
    records_live(&mut r, &mut driver, "second take");
}

#[test]
fn enter_while_recording_keeps_the_last_complete_cycle_of_the_arrangement() {
    let mut r = rig();
    let done = r.a.studio.action("bars", |s, k| s.set_bars(k, 2));
    r.a.report(done);
    // (Its take begins half a bar in.)
    let start = r.start();
    r.feed(start + r.bar);
    assert!(r.lane().region.is_none() && !r.a.rec_lane_enter(), "no cycle yet: enter is not taken");
    let lap = r.lane().lap.expect("a loop").len;
    r.feed(start + 2 * (lap / 4.0) as i64 * r.bar);
    let reg = r.lane().region.expect("offered while it records");
    assert!((reg.beats() - lap).abs() < 1e-6 && r.lane().capturing());
    assert!(r.a.rec_lane_enter());
    r.a.rec_tick();
    assert!(r.a.rec.lane.is_none(), "kept as soon as it is in: {:?}", r.a.status);
    assert_eq!(r.status(), format!("kept {} bars", lap / 4.0));
    assert!(r.source().is_some());
}

/// Track `t`'s input reaches it in the engine.
fn hears(r: &Rig) -> bool {
    r.a.studio.engine.session().track(r.t).unwrap().mixer.input_monitor
}

#[test]
fn the_inspectors_monitor_is_heard_without_the_helper_until_a_take_is_kept() {
    let mut r = rig();
    let press = |r: &mut Rig| drop(r.a.update(Message::Rec(RecMsg::Monitor(r.t.0))));
    press(&mut r);
    assert!(hears(&r) && r.a.monitoring(r.t) && r.a.rec.open.is_none(), "heard, no helper opened");
    press(&mut r);
    assert!(!hears(&r) && !r.a.monitoring(r.t));
    // On, then a take thrown away: heard on.
    press(&mut r);
    r.take();
    assert!(r.a.rec_escape());
    assert!(r.a.rec.open.is_none() && hears(&r), "as before the take");
    // A take kept: the track plays it, not its input.
    r.take();
    r.a.rec_lane_keep();
    assert!(r.source().is_some() && !hears(&r) && !r.a.monitoring(r.t));
    // Monitoring is still on for the next take, and only for it.
    let _ = r.start();
    assert!(hears(&r));
    assert!(r.a.rec_escape());
    assert!(!hears(&r), "only while its helper was open");
}

#[test]
fn the_inspectors_input_section_meters_its_own_track_beside_an_open_helper() {
    let mut r = rig();
    let _ = r.a.update(Message::AddAudio);
    let other = r.a.audio.iter().map(|a| a.track).find(|t| *t != r.t).unwrap();
    let _ = r.a.update(Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Audio(other.0))));
    let start = r.start();
    r.feed(start + r.bar / 8);
    assert!(r.a.rec.levels.meter.live() && !r.a.rec.side.meter.live(), "the section folded: the helper's alone");
    let _ = r.a.update(Message::Rec(RecMsg::Fold));
    r.feed(start + r.bar / 4);
    assert!(r.a.rec.levels.meter.live() && r.a.rec.side.meter.live(), "both");
}
