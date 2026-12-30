//! The arrangement of a session as a live document (stage 3: its own life): played from its
//! tracks, edited in its view, mixed and inspected in the panel, undone and kept.
//!
//! **A document of its own.** While the arrangement view is open, the arrangement is a studio
//! and a player beside the project's (see `scoped`, as the piano room's and a mixdown's chain):
//! the panel's own mixer and inspector work on it unchanged, with their bound controls, and
//! never touch the project. Its player has no output of its own: the thread that feeds the
//! listening ring runs it (`Listening::start_driven`), so what plays is the arrangement as it
//! is now, an edit heard at once, on the project's output. The recorded master beside it plays
//! from its file as before, through its mastering.
//!
//! **Edits** ([`Edit`]) are the engine's own commands (`edit.move_clips`, `edit.trim_clip`,
//! `edit.separate`, `edit.clear`, `automation.set_point`, `automation.clear`), a drag one undo
//! step. In a multitrack group every channel's clip moves with the one shown. The arrangement
//! keeps the recording's length: nothing is moved past its end.
//!
//! **Kept** in the session's folder (`arrangement.scraft`, see `arrangement`) a moment after a
//! change settles and when the view closes; `arrangement.json` then says it was edited. Nothing
//! is ever written back to the project. Its undo steps live with the open view.
//!
//! What has no place here is inert, as in the piano room: the loop's own switches (overrides,
//! variance, code patterns), new tracks, the hotspots' flame, a gamepad's mapping, the
//! auto-automate lanes. A parameter with a lane follows its lane (the lane is edited in the
//! view); one without follows its control.

use super::arrange_view::ArrView;
use super::scoped::{Scope, Scoped};
use super::sessions::SessMsg;
use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::model::unroll::{ArrangeMeta, ArrangedTrack};
use crate::studio::Studio;
use iced::Task;
use serde_json::json;
use soundcraft_engine::Engine;
use soundcraft_engine::model::{AutoParam, ClipContent, ClipId, EditMode, Session, TrackId, TrackKind};
use soundcraft_playback::{Driver, Player};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Quiet time after the last change before the arrangement is written.
const SAVE_AFTER: Duration = Duration::from_millis(800);

/// The arrangement while its view is open: what runs its player, the revision the player has
/// and the one written, since when a change waits to be written.
pub struct Live {
    pub(super) driver: Arc<Mutex<Driver>>,
    rev: u64,
    saved: u64,
    changed: Option<Instant>,
    /// The output's rate: the player renders at it.
    pub(super) out_rate: u32,
    /// The channel its panel inspects; the project's own, put back when the view closes.
    pub tab: Channel,
    kept_tab: Channel,
    /// The undo key of the drag going on.
    gesture: Option<String>,
}

impl Live {
    /// What it holds is not to be written (another arrangement took its place on disk).
    pub(super) fn forget(&mut self) {
        self.saved = u64::MAX;
    }
}

/// An edit of the arrangement. Each says where things end up, not by how much they move, so a
/// drag sends one after the other and the last one stands.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// A clip dragged: its start.
    Move {
        clip: u64,
        to: i64,
    },
    /// A clip's edge dragged: lengthened or shortened.
    Trim {
        clip: u64,
        start: Option<i64>,
        end: Option<i64>,
    },
    /// A track's clip cut in two at a frame.
    Split {
        track: u64,
        at: i64,
    },
    Delete {
        clip: u64,
    },
    /// A point of a lane set (new, or the one that was at `was`).
    Point {
        track: u64,
        param: AutoParam,
        at: i64,
        value: f32,
        was: Option<i64>,
    },
    PointGone {
        track: u64,
        param: AutoParam,
        at: i64,
    },
    /// The pencil: a point at `at`, the points between it and the one drawn before (`from`) gone.
    Draw {
        track: u64,
        param: AutoParam,
        from: Option<i64>,
        at: i64,
        value: f32,
    },
    /// The arrangement's tempo: its blocks and its lanes' points stay on their bars and beats.
    Tempo {
        bpm: f64,
    },
}

/// A lane's parameter as the engine's commands name it.
pub(super) fn param_id(p: &AutoParam) -> String {
    match p {
        AutoParam::Volume => "volume".into(),
        AutoParam::Pan(0) => "pan".into(),
        AutoParam::Pan(_) => "pan2".into(),
        AutoParam::Mute => "mute".into(),
        AutoParam::SendLevel(i) => format!("send_{i}_level"),
        AutoParam::SendPan(i) => format!("send_{i}_pan"),
        AutoParam::SendMute(i) => format!("send_{i}_mute"),
        AutoParam::Plugin { slot, param } => format!("plugin:{slot}:{param}"),
    }
}

/// The clips an edit of `clip` reaches, and their tracks: itself, and in a multitrack group
/// every channel's clip at the same place (they all play alike, see `crate::multitrack`).
fn reach(s: &Session, clip: u64) -> Vec<(TrackId, ClipId)> {
    let Some((track, c)) = s.find_clip(ClipId(clip)) else { return Vec::new() };
    let member = s.track(track).is_some_and(crate::multitrack::is_member);
    if !member {
        return vec![(track, c.id)];
    }
    let (start, length) = (c.start, c.length);
    crate::multitrack::members_in(s, crate::multitrack::shown_as(s, track))
        .into_iter()
        .filter_map(|m| s.track(m)?.clips().iter().find(|x| x.start == start && x.length == length).map(|x| (m, x.id)))
        .collect()
}

/// The tracks an edit of the row of track `t` reaches: itself, or a group's channels.
fn row_tracks(s: &Session, t: u64) -> Vec<u64> {
    let t = TrackId(t);
    if s.track(t).is_some_and(crate::multitrack::is_group) { crate::multitrack::members_in(s, t).iter().map(|m| m.0).collect() } else { vec![t.0] }
}

/// Runs `e` on `studio` in gesture `key`; `frames`: the arrangement's length.
pub(super) fn apply(studio: &mut Studio, key: &str, e: &Edit, frames: i64) -> Result<(), String> {
    let s = studio.engine.session_arc();
    match e {
        Edit::Move { clip, to } => {
            let Some((_, c)) = s.find_clip(ClipId(*clip)) else { return Ok(()) };
            let to = (*to).clamp(0, (frames - c.length).max(0));
            let ids: Vec<u64> = reach(&s, *clip).iter().map(|x| x.1.0).collect();
            if to != c.start {
                studio.merged(key, "edit.move_clips", &json!({"clips": ids, "by": to - c.start}))?;
            }
        }
        Edit::Trim { clip, start, end } => {
            let Some((_, c)) = s.find_clip(ClipId(*clip)) else { return Ok(()) };
            // Never to nothing, never past the recording's ends.
            let start = start.map(|x| x.clamp(0, c.end() - 1));
            let end = end.map(|x| x.clamp(c.start + 1, frames.max(c.start + 1)));
            for (_, id) in reach(&s, *clip) {
                let mut p = json!({"clip": id.0});
                if let Some(x) = start.filter(|x| *x != c.start) {
                    p["start"] = json!(x);
                }
                if let Some(x) = end.filter(|x| *x != c.end()) {
                    p["end"] = json!(x);
                }
                if p.get("start").is_some() || p.get("end").is_some() {
                    studio.merged(key, "edit.trim_clip", &p)?;
                }
            }
        }
        Edit::Split { track, at } => {
            studio.merged(key, "edit.separate", &json!({"tracks": row_tracks(&s, *track), "at": at}))?;
        }
        Edit::Delete { clip } => {
            let all = reach(&s, *clip);
            let tracks: Vec<u64> = all.iter().map(|x| x.0.0).collect();
            let ids: Vec<u64> = all.iter().map(|x| x.1.0).collect();
            if !ids.is_empty() {
                studio.merged(key, "edit.clear", &json!({"tracks": tracks, "clips": ids, "start": 0, "end": 0}))?;
            }
        }
        Edit::Point { track, param, at, value, was } => {
            let id = param_id(param);
            if let Some(was) = was.filter(|w| w != at) {
                studio.merged(key, "automation.clear", &json!({"track": track, "param": id, "start": was, "end": was + 1}))?;
            }
            studio.merged(key, "automation.set_point", &json!({"track": track, "param": id, "at": (*at).clamp(0, frames), "value": value}))?;
            read_lanes(studio, key, *track)?;
        }
        Edit::PointGone { track, param, at } => {
            studio.merged(key, "automation.clear", &json!({"track": track, "param": param_id(param), "start": at, "end": at + 1}))?;
        }
        Edit::Draw { track, param, from, at, value } => {
            let id = param_id(param);
            let at = (*at).clamp(0, frames);
            if let Some(from) = from.filter(|f| *f != at) {
                let (a, b) = if from < at { (from + 1, at) } else { (at + 1, from) };
                studio.merged(key, "automation.clear", &json!({"track": track, "param": id, "start": a, "end": b}))?;
            }
            studio.merged(key, "automation.set_point", &json!({"track": track, "param": id, "at": at, "value": value}))?;
            read_lanes(studio, key, *track)?;
        }
        Edit::Tempo { bpm } => retime(studio, key, &s, *bpm)?,
    }
    Ok(())
}

/// The arrangement `s` of `studio` at `bpm`: every block and every lane's point where its bar
/// and beat now are. Notes are kept in beats and follow by themselves; audio is not stretched,
/// so an arrangement with audio blocks keeps its tempo.
fn retime(studio: &mut Studio, key: &str, s: &Session, bpm: f64) -> Result<(), String> {
    let was = s.tempo.tempo_at_tick(0);
    if !(bpm.is_finite() && bpm > 0.0) || (was - bpm).abs() < 1e-9 {
        return Ok(());
    }
    if s.tracks.iter().any(|t| t.clips().iter().any(|c| !matches!(c.content, ClipContent::Midi { .. }))) {
        return Err("the tempo stays: audio blocks cannot follow another tempo yet".into());
    }
    let k = was / bpm;
    let at = |x: i64| (x as f64 * k).round() as i64;
    // Each track's blocks in order, and each lane's points.
    let mut tracks: Vec<Vec<(u64, i64, i64)>> = s
        .tracks
        .iter()
        .map(|t| {
            let mut clips: Vec<(u64, i64, i64)> = t.clips().iter().map(|c| (c.id.0, c.start, c.end())).collect();
            clips.sort_by_key(|c| c.1);
            clips
        })
        .collect();
    let lanes: Vec<(u64, String, Vec<(i64, f32)>)> = s
        .tracks
        .iter()
        .flat_map(|t| {
            t.automation
                .iter()
                .filter(|l| !l.points.is_empty())
                .map(move |l| (t.id.0, param_id(&l.param), l.points.iter().map(|p| (p.at, p.value)).collect()))
        })
        .collect();
    studio.merged(key, "event.tempo", &json!({"bpm": bpm, "at": 0}))?;
    // In an order in which no block is ever moved or lengthened over its neighbour: slower,
    // the last first, each moved and then lengthened; faster, the first first, each shortened
    // and then moved.
    for clips in &mut tracks {
        if k > 1.0 {
            clips.reverse();
        }
        for (id, start, end) in clips.iter().copied() {
            let (to, len) = (at(start), (at(end) - at(start)).max(1));
            let moved = |studio: &mut Studio| -> Result<(), String> {
                if to != start {
                    studio.merged(key, "edit.move_clips", &json!({"clips": [id], "by": to - start}))?;
                }
                Ok(())
            };
            if k > 1.0 {
                moved(studio)?;
                studio.merged(key, "edit.trim_clip", &json!({"clip": id, "end": to + len}))?;
            } else {
                studio.merged(key, "edit.trim_clip", &json!({"clip": id, "end": start + len}))?;
                moved(studio)?;
            }
        }
    }
    for (track, param, pts) in lanes {
        studio.merged(key, "automation.clear", &json!({"track": track, "param": param, "start": 0, "end": i64::MAX / 4}))?;
        for (x, value) in pts {
            studio.merged(key, "automation.set_point", &json!({"track": track, "param": param, "at": at(x), "value": value}))?;
        }
    }
    Ok(())
}

/// A track with a lane written into reads its lanes (one unrolled without any did not).
fn read_lanes(studio: &mut Studio, key: &str, track: u64) -> Result<(), String> {
    let reads = studio.engine.session().track(TrackId(track)).is_none_or(|t| t.mixer.automation_mode.reads());
    if reads {
        return Ok(());
    }
    studio.merged(key, "mix.automation_mode", &json!({"track": track, "mode": "read"})).map(drop)
}

/// The arrangement's file's description after an edit: its tracks as they are now.
fn described(s: &Session, meta: &ArrangeMeta) -> ArrangeMeta {
    let tracks = s
        .tracks
        .iter()
        .filter(|t| t.kind != TrackKind::Master && !crate::multitrack::is_member(t))
        .map(|t| {
            let group = crate::multitrack::is_group(t);
            ArrangedTrack {
                id: t.id.0,
                name: t.name.clone(),
                kind: if group { "audio".into() } else { format!("{:?}", t.kind).to_lowercase() },
                clips: if group {
                    crate::multitrack::members_in(s, t.id).first().and_then(|m| s.track(*m)).map_or(0, |m| m.clips().len())
                } else {
                    t.clips().len()
                },
                lanes: t.automation.iter().filter(|l| !l.points.is_empty()).map(|l| l.param.label()).collect(),
            }
        })
        .collect();
    ArrangeMeta { tracks, edited: Some(crate::model::project::now()), ..meta.clone() }
}

impl Tangents {
    /// Whether the arrangement view is open with its document live.
    pub(super) fn arr_live(&self) -> bool {
        self.sess.arr.as_ref().is_some_and(|v| v.live.is_some())
    }

    /// Whether the arrangement stands in for the project's document now (see `scoped`).
    pub(super) fn arr_scoped(&self) -> bool {
        self.arr_live() && self.room_scoped()
    }

    /// The channel the arrangement's panel inspects (one that is still there).
    pub(super) fn arr_tab(&self) -> Channel {
        let ch = self.sess.arr.as_ref().and_then(|v| v.live.as_ref()).map_or(Channel::Main, |l| l.tab);
        match ch {
            Channel::Inst(_) => Channel::Inst(self.studio.active),
            c if self.studio.channel_track(c).is_some() => c,
            _ => Channel::Main,
        }
    }

    pub(super) fn arr_set_tab(&mut self, ch: Channel) {
        if let Channel::Inst(i) = ch {
            self.studio.set_active(i);
        }
        if let Some(l) = self.sess.arr.as_mut().and_then(|v| v.live.as_mut()) {
            if l.tab != ch {
                self.view.fx_open.clear();
            }
            l.tab = ch;
        }
        // Its track is the row picked in the view (a track with a row).
        let track = self.studio.channel_track(ch).map(|t| t.0);
        if let Some(v) = &mut self.sess.arr
            && let Some(t) = track.filter(|t| v.has_row(*t))
        {
            v.row = Some(t);
        }
    }

    /// The arrangement `s` made live: its studio and player beside the project's.
    pub(super) fn arr_doc_open(&mut self, mut s: Session, meta: &ArrangeMeta, colours: &[(u64, iced::Color)]) -> Live {
        // A mixdown's chain has the place while its page shows; the piano room while it slides away.
        self.master_close(true);
        if Scoped::alt(&self.studio).is_some() {
            self.room_free();
        }
        // Clips move freely (the view snaps them), and the lanes stay where they are.
        s.edit.edit_mode = EditMode::Slip;
        s.edit.automation_follows_edit = false;
        s.edit.click = false;
        let studio = Studio::arranged(Engine::new(s), meta.rolls.iter().map(|t| TrackId(*t)).collect());
        let out_rate = Scoped::main(&self.player).device_rate.max(1);
        let (player, driver) = Player::driven_at(studio.engine.session_arc(), out_rate);
        player.set_click(Some(false));
        let grains = soundcraft_mix::Grains::default();
        for (t, stretch, grain) in &meta.grains {
            let _ = grains.set(TrackId(*t), Some(soundcraft_mix::GrainSet { stretch: *stretch, grain: *grain }.clamped()));
        }
        player.set_grains(Arc::new(grains));
        player.update_session(studio.engine.session_arc());
        let rev = studio.engine.revision;
        let file = crate::model::project::ProjectFile::new("arrangement".into(), crate::model::project::now());
        let mut projects = super::Projects::new(None, file, rev);
        projects.store = Scoped::main(&self.projects).store.clone();
        projects.placeholder = true;
        // Its channels in the colours they have in the project.
        for (t, c) in colours {
            projects.set_color(*t, Some(crate::ui::palette::hex(*c)));
        }
        let tab = studio.instruments().first().map_or(Channel::Main, |_| Channel::Inst(0));
        Scoped::set_alt(&mut self.studio, Some(studio));
        Scoped::set_alt(&mut self.player, Some(player));
        Scoped::set_alt(&mut self.projects, Some(projects));
        Scoped::set_alt(&mut self.meters, Some(super::mixer::Meters::default()));
        Scoped::set_alt(&mut self.fx_seen, Some(None));
        self.view.fx_open.clear();
        Live { driver: Arc::new(Mutex::new(driver)), rev, saved: rev, changed: None, out_rate, tab, kept_tab: self.view.tab, gesture: None }
    }

    /// The arrangement kept and let go, the view closed; the page's own chain back in its place.
    pub(super) fn arr_close(&mut self) {
        let Some(mut v) = self.sess.arr.take() else { return };
        // The reader first, so the player's instances go here, on this thread.
        v.listening = None;
        let Some(live) = v.live.take() else {
            if self.sess.page.is_some() {
                self.master_open();
            }
            return;
        };
        self.sess.arr = Some(v);
        self.arr_live_end(&live);
        self.arr_save(&live);
        self.sess.arr = None;
        if let Some(p) = Scoped::alt_mut(&mut self.player) {
            p.close_editors();
        }
        drop(live);
        Scoped::set_alt(&mut self.studio, None);
        Scoped::set_alt(&mut self.projects, None);
        Scoped::set_alt(&mut self.player, None);
        Scoped::set_alt(&mut self.meters, None);
        Scoped::set_alt(&mut self.fx_seen, None);
        self.view.fx_open.clear();
        self.view.tuners.clear();
        // The toolbar's tempo is the project's again.
        self.tempo_drag = None;
        self.tempo_text = super::fmt_bpm(Scoped::main(&self.studio).bpm());
        // (Whatever read the arrangement as the project's: the project is read again.)
        self.last_rev = Scoped::main(&self.studio).engine.revision.wrapping_add(1);
        if self.sess.page.is_some() {
            self.master_open();
        }
    }

    /// A drag's undo step closed, the project's tab back.
    fn arr_live_end(&mut self, live: &Live) {
        if let Some(s) = Scoped::alt_mut(&mut self.studio) {
            s.end_gesture();
        }
        self.view.tab = live.kept_tab;
    }

    /// The arrangement written if it changed since it was (hosted effects at the state their
    /// instances hold).
    fn arr_save(&mut self, live: &Live) {
        let (Some(s), Some(player), Some(v)) = (Scoped::alt(&self.studio), Scoped::alt(&self.player), self.sess.arr.as_ref()) else { return };
        if s.engine.revision == live.saved || live.saved == u64::MAX {
            return;
        }
        let dir = v.dir.clone();
        let session = s.engine.session_arc();
        let hosted = |plugin: &str| soundcraft_dsp::plugin_info(plugin).is_none();
        let mut slots: Vec<(TrackId, usize)> = Vec::new();
        for t in &session.tracks {
            if t.instrument.as_ref().is_some_and(|i| hosted(&i.plugin)) {
                slots.push((t.id, soundcraft_mix::INSTRUMENT_SLOT));
            }
            slots.extend(t.mixer.inserts.iter().enumerate().filter(|(_, i)| i.as_ref().is_some_and(|i| hosted(&i.plugin))).map(|(k, _)| (t.id, k)));
        }
        let states = if slots.is_empty() { Vec::new() } else { player.capture_states_of(&slots) };
        // (Its length and tempo as they are now: what an export reads.)
        let meta = ArrangeMeta { frames: v.session.frames, bpm: v.session.bpm, ..described(&session, &v.meta) };
        let r = (|| {
            let s = Scoped::alt_mut(&mut self.studio).ok_or("no arrangement")?;
            s.store_plugin_states(states)?;
            super::arrangement::save(&dir, &s.engine.session_arc(), &meta)
        })();
        let rev = Scoped::alt(&self.studio).map_or(live.saved, |s| s.engine.revision);
        if let Some(v) = &mut self.sess.arr {
            if r.is_ok() {
                v.meta = meta;
            }
            if let Some(l) = &mut v.live {
                (l.saved, l.rev, l.changed) = (rev, rev, None);
            }
        }
        if let Some(p) = &mut self.sess.page
            && r.is_ok()
        {
            p.arrangement = ArrangeMeta::read(&p.dir).ok();
        }
        self.report(r);
    }

    /// The arrangement written now (before an export reads its file).
    pub(super) fn arr_save_now(&mut self) {
        let Some(live) = self.sess.arr.as_mut().and_then(|v| v.live.take()) else { return };
        if let Some(s) = Scoped::alt_mut(&mut self.studio) {
            s.end_gesture();
        }
        self.arr_save(&live);
        if let Some(v) = &mut self.sess.arr {
            // (What `arr_save` noted is on a document that was taken out: noted again here.)
            let rev = Scoped::alt(&self.studio).map_or(live.saved, |s| s.engine.revision);
            v.live = Some(Live { saved: rev, rev, changed: None, gesture: None, ..live });
        }
        self.arr_heard();
    }

    /// The player has the arrangement as it is now and the view its rows; a change is noted, to
    /// be written.
    pub(super) fn arr_heard(&mut self) {
        {
            // (Effects in another order keep their instances.)
            let _g = Scope::enter(&self.scope_on);
            if self.arr_scoped() {
                self.follow_moved_inserts();
            }
        }
        let (Some(s), Some(v)) = (Scoped::alt(&self.studio), self.sess.arr.as_mut()) else { return };
        let Some(l) = v.live.as_mut() else { return };
        if s.engine.revision == l.rev {
            return;
        }
        l.rev = s.engine.revision;
        l.changed = Some(Instant::now());
        let session = s.engine.session_arc();
        v.read(&session);
        if let Some(p) = Scoped::alt(&self.player) {
            p.update_session(session);
        }
    }

    /// One edit of the arrangement (see [`Edit`]); `last`: the drag it belongs to ends with it.
    pub(super) fn arr_edit(&mut self, e: &Edit, last: bool) {
        let Some(frames) = self.sess.arr.as_ref().filter(|v| v.live.is_some()).map(|v| i64::try_from(v.session.frames).unwrap_or(i64::MAX)) else {
            return;
        };
        let Some(s) = Scoped::alt_mut(&mut self.studio) else { return };
        let key = match self.sess.arr.as_ref().and_then(|v| v.live.as_ref()).and_then(|l| l.gesture.clone()) {
            Some(k) => k,
            None => s.gesture("arrange"),
        };
        let r = apply(s, &key, e, frames);
        if last {
            s.end_gesture();
        }
        if let Some(l) = self.sess.arr.as_mut().and_then(|v| v.live.as_mut()) {
            l.gesture = (!last).then_some(key);
        }
        self.report(r);
        self.arr_heard();
    }

    /// A drag ended: its edits are one undo step.
    pub(super) fn arr_edit_end(&mut self) {
        if let Some(s) = Scoped::alt_mut(&mut self.studio) {
            s.end_gesture();
        }
        if let Some(l) = self.sess.arr.as_mut().and_then(|v| v.live.as_mut()) {
            l.gesture = None;
        }
    }

    /// The arrangement's last step undone (`back`) or done again.
    pub(super) fn arr_undo(&mut self, back: bool) {
        if !self.arr_live() {
            return;
        }
        self.arr_edit_end();
        let Some(s) = Scoped::alt_mut(&mut self.studio) else { return };
        let label = if back { s.engine.undo_label() } else { s.engine.redo_label() }.map(str::to_lowercase);
        let did = if back { s.engine.undo() } else { s.engine.redo() };
        if did {
            let what = label.unwrap_or_default();
            self.status = Some((format!("{} {what}", if back { "undid" } else { "did again" }).trim().to_string(), Instant::now()));
        }
        if let Some(v) = &mut self.sess.arr {
            v.selected = None;
        }
        self.arr_heard();
        self.arr_tempo_shown();
    }

    // ---- the tempo ---------------------------------------------------------------------------

    /// The arrangement's tempo.
    pub(super) fn arr_bpm(&self) -> f64 {
        Scoped::alt(&self.studio).map_or_else(|| self.sess.arr.as_ref().map_or(120.0, |v| v.session.bpm), Studio::bpm)
    }

    /// The toolbar's tempo field says the arrangement's tempo.
    fn arr_tempo_shown(&mut self) {
        if self.arr_live() {
            self.tempo_text = super::fmt_bpm(self.arr_bpm());
        }
    }

    /// The arrangement at `bpm` (`last`: a step of its own, not part of a drag). What plays
    /// goes on where it was, on the same beat.
    fn arr_tempo(&mut self, bpm: f64, last: bool) {
        if !self.arr_live() || (bpm - self.arr_bpm()).abs() < 1e-6 {
            return;
        }
        let playing = self.arr_stop();
        self.arr_edit(&Edit::Tempo { bpm }, last);
        if playing {
            let _ = self.arr_msg(super::arrange_view::ArrMsg::Play);
        }
    }

    /// Typing in the toolbar's tempo field: every valid value at once, as in the project (each
    /// a step of its own: nothing says when a typing is over).
    pub(super) fn arr_tempo_input(&mut self, s: &str) {
        let clean: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.').take(6).collect();
        self.tempo_text.clone_from(&clean);
        if let Ok(bpm) = clean.parse::<f64>()
            && (super::edit::BPM_MIN..=super::edit::BPM_MAX).contains(&bpm)
        {
            self.arr_tempo(bpm, true);
        }
    }

    /// The wheel or a chevron: a step of the tempo, an undo step of its own.
    pub(super) fn arr_tempo_step(&mut self, d: f64) {
        self.arr_tempo((self.arr_bpm().round() + d).clamp(super::edit::BPM_MIN, super::edit::BPM_MAX), true);
        self.arr_tempo_shown();
    }

    /// A drag on the tempo (`dy` from where it began; `fine`: in tenths).
    pub(super) fn arr_tempo_drag(&mut self, dy: f32, fine: bool) {
        let start = match self.tempo_drag {
            Some(v) => v,
            None => {
                self.arr_edit_end();
                self.arr_bpm()
            }
        };
        let v = (start - f64::from(dy) * if fine { 0.05 } else { 0.25 }).clamp(super::edit::BPM_MIN, super::edit::BPM_MAX);
        self.tempo_drag = Some(v);
        let bpm = if fine { (v * 10.0).round() / 10.0 } else { v.round() };
        self.arr_tempo(bpm, false);
        self.tempo_text = super::fmt_bpm(bpm);
    }

    /// The typing or the drag is done: its undo step closed, the field says the tempo.
    pub(super) fn arr_tempo_done(&mut self) {
        self.tempo_drag = None;
        self.arr_edit_end();
        self.arr_tempo_shown();
    }

    /// Whether the arrangement has a step to undo (`back`) or to do again.
    pub(super) fn arr_can_undo(&self, back: bool) -> bool {
        self.arr_live() && Scoped::alt(&self.studio).is_some_and(|s| if back { s.engine.can_undo() } else { s.engine.can_redo() })
    }

    /// Upkeep: the plug-ins' windows, the meters, the arrangement written once a change settles.
    pub(super) fn arr_doc_tick(&mut self, now: Instant) {
        if !self.arr_live() {
            return;
        }
        let listening = self.sess.arr.as_ref().is_some_and(|v| v.listening.is_some());
        let mut edited = false;
        if let Some(p) = Scoped::alt(&self.player) {
            edited = !p.idle().is_empty() | !p.changed_states().is_empty();
        }
        if let Some(l) = self.sess.arr.as_mut().and_then(|v| v.live.as_mut()) {
            if edited {
                l.changed = Some(now);
            }
            // At rest nothing runs the player: what was sent to it is taken here.
            if !listening {
                l.driver.lock().unwrap_or_else(PoisonError::into_inner).render_into(&mut [0.0; 2]);
            }
        }
        if let (Some(m), Some(p)) = (Scoped::alt_mut(&mut self.meters), Scoped::alt(&self.player)) {
            m.tick(p, now);
        }
        let settled = self.sess.arr.as_ref().and_then(|v| v.live.as_ref()).and_then(|l| l.changed);
        let gesture = Scoped::alt(&self.studio).is_some_and(|s| s.engine.merge_key().is_some()) || self.bind.held();
        if settled.is_some_and(|t| now.saturating_duration_since(t) >= SAVE_AFTER) && !gesture {
            self.arr_save_now();
        }
    }

    /// A message of the arrangement's panel (the mixer's and the inspector's own controls),
    /// handled with the arrangement in place; what has no place here goes nowhere (see the
    /// module notes).
    pub(super) fn arr_inner(&mut self, m: Message) -> Task<Message> {
        use super::bind::BoundInput;
        use super::mixer::MixMsg;
        use crate::ui::knob::{KnobEvent, KnobInput};
        if !self.arr_live() {
            return Task::none();
        }
        match m {
            Message::InRow(_, m) => return self.arr_inner(*m),
            // Popups and the panel's own shape are the view's.
            Message::Toggle(_) | Message::Dismiss | Message::Insp(_) | Message::Info(_) | Message::ToggleSynthPane => return self.handle(m),
            Message::Hot(super::hotspots::HotMsg::Fold(_)) => {}
            Message::Bound(ref e) if e.spot().is_some() || matches!(e.input, BoundInput::Knob(KnobInput::Lane)) => return Task::none(),
            Message::Knob(KnobEvent { input: KnobInput::Lane | KnobInput::Context(_), .. }) => return Task::none(),
            // The sound's own: the mixer, the instruments and the effects.
            Message::Bound(_)
            | Message::Knob(_)
            | Message::Mix(_)
            | Message::Choice(..)
            | Message::SynthPad(..)
            | Message::NoiseLift(_)
            | Message::Space(_)
            | Message::Chop(_)
            | Message::Mid(_)
            | Message::DrumKit(_)
            | Message::ToggleMute(_)
            | Message::OpenEditor(_)
            | Message::Inst(_)
            | Message::SetInstrument(..) => {}
            _ => return Task::none(),
        }
        // (The mixer's part of the loop: a track stopped, removed or doubled, a drum row muted.)
        let edit = super::bind::bound_in(&m).and_then(|e| e.apply.as_deref()).unwrap_or(&m);
        if matches!(edit, Message::Mix(MixMsg::PlayStop(_) | MixMsg::RemoveTrack(_) | MixMsg::DuplicateTrack(_) | MixMsg::RowMute(..))) {
            return Task::none();
        }
        let structural =
            matches!(m, Message::Inst(_) | Message::SetInstrument(..) | Message::Mix(MixMsg::AddFx(_) | MixMsg::RemoveFx(_) | MixMsg::MoveFx(..)));
        if structural {
            self.arr_quiet();
        }
        let last = self.last_rev;
        let task = {
            let _g = Scope::enter(&self.scope_on);
            self.handle(m)
        };
        if self.last_rev != last {
            // (Something read the arrangement as the project's: the project is read again.)
            self.last_rev = Scoped::main(&self.studio).engine.revision.wrapping_add(1);
        }
        self.arr_heard();
        task.map(|m| Message::Sess(SessMsg::Arr(super::arrange_view::ArrMsg::Inner(Box::new(m)))))
    }

    /// The arrangement stops playing (the master goes on).
    pub(super) fn arr_quiet(&mut self) {
        if self.sess.arr.as_ref().is_some_and(|v| v.playing.is_some()) {
            self.arr_stop();
        }
    }
}

impl ArrView {
    /// The value a lane's parameter has at rest on its track (where it has no points).
    pub(super) fn rest_of(t: &soundcraft_engine::model::Track, p: &AutoParam) -> f32 {
        match p {
            AutoParam::Volume => t.mixer.volume_db,
            AutoParam::Pan(i) => t.mixer.pan.get(usize::from(*i)).copied().unwrap_or(0.0),
            AutoParam::Mute => f32::from(u8::from(t.mixer.mute)),
            AutoParam::SendLevel(i) => t.mixer.sends.get(usize::from(*i)).and_then(Option::as_ref).map_or(-60.0, |s| s.level_db),
            AutoParam::SendPan(i) => t.mixer.sends.get(usize::from(*i)).and_then(Option::as_ref).map_or(0.0, |s| s.pan),
            AutoParam::SendMute(i) => t.mixer.sends.get(usize::from(*i)).and_then(Option::as_ref).map_or(0.0, |s| f32::from(u8::from(s.mute))),
            AutoParam::Plugin { slot, param } => {
                let default = |plugin: &str| soundcraft_dsp::plugin_info(plugin).and_then(|i| i.param(param)).map(|p| p.default);
                if soundcraft_mix::instrument_lane_param(p).is_some() {
                    t.instrument.as_ref().and_then(|i| i.params.get(param).copied().or_else(|| default(&i.plugin))).unwrap_or(0.0)
                } else {
                    let ins = t.mixer.inserts.get(usize::from(*slot)).and_then(Option::as_ref);
                    ins.and_then(|i| i.params.get(param).copied().or_else(|| default(&i.plugin))).unwrap_or(0.0)
                }
            }
        }
    }

    /// The range a lane's values are drawn and set in: the parameter's own where it is known.
    pub(super) fn range_of(t: &soundcraft_engine::model::Track, p: &AutoParam, pts: &[(i64, f32)]) -> (f32, f32) {
        let info = |plugin: &str, param: &str| soundcraft_dsp::plugin_info(plugin).and_then(|i| i.param(param)).map(|p| (p.min, p.max));
        let known = match p {
            AutoParam::Volume | AutoParam::SendLevel(_) => Some((-60.0, 12.0)),
            AutoParam::Pan(_) | AutoParam::SendPan(_) => Some((-1.0, 1.0)),
            AutoParam::Mute | AutoParam::SendMute(_) => Some((0.0, 1.0)),
            AutoParam::Plugin { slot, .. } if *slot == soundcraft_mix::VARIANCE_LANE_SLOT => Some((0.0, 1.0)),
            AutoParam::Plugin { param, .. } if soundcraft_mix::instrument_lane_param(p).is_some() => {
                t.instrument.as_ref().and_then(|i| info(&i.plugin, param))
            }
            AutoParam::Plugin { slot, param } => {
                t.mixer.inserts.get(usize::from(*slot)).and_then(Option::as_ref).and_then(|i| info(&i.plugin, param))
            }
        };
        known.filter(|(a, b)| b > a).unwrap_or_else(|| {
            let (a, b) = pts.iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p.1), m.1.max(p.1)));
            if pts.is_empty() {
                (0.0, 1.0)
            } else if (b - a).abs() < 1e-6 {
                (a - 1.0, b + 1.0)
            } else {
                (a, b)
            }
        })
    }
}
