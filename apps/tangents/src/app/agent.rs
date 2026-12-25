//! The command layer an agent drives (see `cli`): each [`Command`] runs against the app on an
//! open project, as the app's own controls would, and answers with a [`Reply`] (JSON for a
//! program, text for a person). Every command that changes the document is exactly one undo
//! step (its history label starts with "agent: ", see [`Tangents::agent_mode`]); saving is the
//! caller's. Kept free of argument parsing, so a live-control channel or an MCP face can use it
//! too.

use super::Tangents;
use super::pattern::PatternFail;
use crate::model::drums::ROWS;
use crate::model::settings;
use crate::pattern;
use serde_json::{Value, json};
use soundcraft_engine::model::{TrackId, TrackKind};
use std::fmt::Write as _;
use std::path::PathBuf;

/// What an agent asks of an open project.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// The orienting dump: tempo, key, bars, tracks with their patterns, counts, history.
    State,
    TrackList,
    /// A synth (canvas instrument), roll (piano roll instrument) or drums track, maybe named.
    TrackAdd {
        kind: TrackKind2,
        name: Option<String>,
    },
    PatternSet {
        track: String,
        text: String,
    },
    PatternGet {
        track: String,
    },
    /// Print (None) or set.
    Tempo(Option<f64>),
    Key(Option<String>),
    Bars(Option<i64>),
    Swing(Option<f64>),
    Undo,
    Redo,
    History,
    /// The text picture of what plays, at most `bars` bars.
    Render {
        bars: i64,
    },
    /// The arrangement `passes` times (and a tail of `tail` seconds at most) to a WAV, measured.
    Bounce {
        out: PathBuf,
        passes: u32,
        tail: f64,
    },
}

/// The kinds of track an agent can add.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind2 {
    Synth,
    Roll,
    Drums,
}

impl Command {
    /// Whether it changes the project (then the caller saves it).
    pub fn mutates(&self) -> bool {
        match self {
            Command::TrackAdd { .. } | Command::PatternSet { .. } | Command::Undo | Command::Redo => true,
            Command::Tempo(v) | Command::Swing(v) => v.is_some(),
            Command::Key(v) => v.is_some(),
            Command::Bars(v) => v.is_some(),
            _ => false,
        }
    }
}

/// A command's answer: the same thing for a program (`json`) and a person (`text`).
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub json: Value,
    pub text: String,
}

impl Reply {
    fn new(json: Value, text: impl Into<String>) -> Reply {
        Reply { json, text: text.into() }
    }
}

/// Ticks of a sixteenth: the drum grid's step.
const SIXTEENTH: i64 = soundcraft_time::TICKS_PER_QUARTER / 4;
/// The most notes a bar lists in `render`.
const NOTES_A_BAR: usize = 48;

impl Tangents {
    /// From now on new history steps are labelled "agent: …".
    pub fn agent_mode(&mut self) {
        "agent: ".clone_into(&mut self.hist.prefix);
    }

    /// Whether the patterns' notes have been read (an opened project shows them at once).
    #[cfg(test)]
    pub fn patterns_read(&self) -> bool {
        self.pattern.generated.values().any(|g| !g.0.is_empty())
    }

    /// Runs `c` (see [`Command`]); an error is said in one line.
    pub fn agent(&mut self, c: &Command) -> Result<Reply, String> {
        let r = match c {
            Command::State => Ok(self.agent_state()),
            Command::TrackList => Ok(self.agent_tracks()),
            Command::TrackAdd { kind, name } => self.agent_add_track(*kind, name.as_deref()),
            Command::PatternSet { track, text } => self.agent_set_pattern(track, text),
            Command::PatternGet { track } => self.agent_get_pattern(track),
            Command::Tempo(v) => self.agent_tempo(*v),
            Command::Key(v) => self.agent_key(v.as_deref()),
            Command::Bars(v) => self.agent_bars(*v),
            Command::Swing(v) => Ok(self.agent_swing(*v)),
            Command::Undo => self.agent_undo(false),
            Command::Redo => self.agent_undo(true),
            Command::History => Ok(self.agent_history()),
            Command::Render { bars } => Ok(self.agent_render(*bars)),
            Command::Bounce { out, passes, tail } => self.agent_bounce(out, *passes, *tail),
        };
        self.settle_agent();
        r
    }

    /// What every update ends with: the document read back, new steps into the history.
    fn settle_agent(&mut self) {
        self.sync();
        self.history_sync();
    }

    // ---- tracks ----------------------------------------------------------------------------

    /// The tracks that play: instrument and audio tracks, by id.
    pub(super) fn music_tracks(&self) -> Vec<(TrackId, String)> {
        let mut out: Vec<(TrackId, String)> = self
            .studio
            .engine
            .session()
            .tracks
            .iter()
            // A multitrack group is one track, its channels none (see `crate::multitrack`).
            .filter(|t| matches!(t.kind, TrackKind::Instrument | TrackKind::Audio | TrackKind::Folder) && !crate::multitrack::is_member(t))
            .map(|t| (t.id, t.name.clone()))
            .collect();
        out.sort_by_key(|t| t.0.0);
        out
    }

    /// What kind of track `t` is: drums, roll, synth or audio.
    fn kind_of(&self, t: TrackId) -> &'static str {
        if self.studio.is_drum_track(t) {
            "drums"
        } else if self.studio.is_roll_track(t) {
            "roll"
        } else if self.studio.instruments().iter().any(|i| i.track == t) {
            "synth"
        } else if self.studio.is_audio_track(t) {
            "audio"
        } else {
            "other"
        }
    }

    /// A track by id (`3`) or name (`drums`, any case).
    fn find_track(&self, what: &str) -> Result<TrackId, String> {
        let all = self.music_tracks();
        if let Ok(n) = what.trim().parse::<u64>()
            && let Some(t) = all.iter().find(|t| t.0.0 == n)
        {
            return Ok(t.0);
        }
        let named: Vec<&(TrackId, String)> = all.iter().filter(|t| t.1.eq_ignore_ascii_case(what.trim())).collect();
        match named.as_slice() {
            [one] => Ok(one.0),
            [] => Err(format!("no track `{what}` (tracks: {})", all.iter().map(|t| format!("{} {}", t.0.0, t.1)).collect::<Vec<_>>().join(", "))),
            many => {
                Err(format!("`{what}` names several tracks: use an id ({})", many.iter().map(|t| t.0.0.to_string()).collect::<Vec<_>>().join(", ")))
            }
        }
    }

    /// The clip of instrument or drum track `t`.
    fn clip_of(&self, t: TrackId) -> Option<soundcraft_engine::model::ClipId> {
        let insts = self.studio.instruments().into_iter().chain(self.studio.roll_tracks());
        insts.map(|i| (i.track, i.clip)).chain(self.studio.drum_tracks().into_iter().map(|d| (d.track, d.clip))).find(|x| x.0 == t).map(|x| x.1)
    }

    /// One track as `state` and `track list` show it.
    fn track_json(&self, t: TrackId, name: &str) -> Value {
        let s = self.studio.engine.session();
        let track = s.track(t);
        let set = settings::of(&self.projects.meta.tracks, t.0);
        // A drum track's two chains apart (see `drum_fx`).
        let chain = |b: bool| -> Vec<&str> {
            let on = |tr: &soundcraft_engine::model::Track, i: &soundcraft_engine::model::Insert| soundcraft_mix::drum_chains::on_b(tr, i) == b;
            track.map(|tr| tr.mixer.inserts.iter().flatten().filter(|i| on(tr, i)).map(|i| i.plugin.as_str()).collect()).unwrap_or_default()
        };
        let (effects, effects_b) = (chain(false), chain(true));
        let kind = self.kind_of(t);
        let mut v = json!({
            "id": t.0,
            "name": name,
            "kind": kind,
            "instrument": track.and_then(|tr| tr.instrument.as_ref()).map(|i| i.plugin.clone()),
            "mute": track.is_some_and(|tr| tr.mixer.mute),
            "effects": effects,
        });
        let Some(o) = v.as_object_mut() else { return v };
        let rows_b = self.studio.rows_b(t);
        if rows_b != 0 || !effects_b.is_empty() {
            o.insert("chain_b".into(), json!({"rows": crate::drum_fx::names(rows_b), "effects": effects_b}));
        }
        if let Some(k) = &set.kit {
            o.insert("kit".into(), json!(k.id));
        }
        if let Some(p) = &set.pattern {
            o.insert("pattern".into(), json!(p));
        }
        if set.code.is_some() && set.code != set.pattern {
            o.insert("draft".into(), json!(set.code));
        }
        if let Some(clip) = self.clip_of(t) {
            let generated = self.studio.generated_of(clip).len();
            if kind == "drums" {
                o.insert("hits".into(), json!(self.studio.drum_hits_of(t).len()));
            } else {
                o.insert("notes".into(), json!(self.studio.notes_of(clip).len()));
                o.insert("shape_notes".into(), json!(self.studio.rendered_notes_of(clip).len()));
            }
            o.insert("pattern_notes".into(), json!(generated));
        }
        if kind == "synth"
            && let Some(i) = self.studio.instruments().iter().position(|x| x.track == t)
        {
            o.insert("shapes".into(), json!(self.projects.meta.shapes.iter().filter(|s| s.inst == i).count()));
        }
        if kind == "audio" {
            o.insert("clips".into(), json!(track.map_or(0, |tr| tr.clips().len())));
        }
        v
    }

    fn agent_tracks(&self) -> Reply {
        let tracks: Vec<Value> = self.music_tracks().iter().map(|(t, n)| self.track_json(*t, n)).collect();
        let text = tracks.iter().map(track_line).collect::<Vec<_>>().join("\n");
        Reply::new(json!({ "tracks": tracks }), text)
    }

    fn agent_add_track(&mut self, kind: TrackKind2, name: Option<&str>) -> Result<Reply, String> {
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        let key = self.studio.gesture(match kind {
            TrackKind2::Synth => "instrument-add",
            TrackKind2::Roll => "keys-add",
            TrackKind2::Drums => "drums-add",
        });
        let r = self.add_track_in(&key, kind, name);
        self.studio.end_gesture();
        let t = r?;
        self.studio.monitor_all();
        self.player.update_session(self.studio.engine.session_arc());
        match kind {
            TrackKind2::Synth => {
                if let Some(i) = self.studio.instruments().iter().position(|x| x.track == t) {
                    self.set_active(i);
                }
            }
            TrackKind2::Roll => {
                self.sync_rolls();
                self.edit_roll(t);
            }
            TrackKind2::Drums => self.focus_drums(t),
        }
        self.settle_agent();
        let n = self.studio.engine.session().track(t).map(|x| x.name.clone()).unwrap_or_default();
        let v = self.track_json(t, &n);
        Ok(Reply::new(json!({ "added": v }), format!("added {}", track_line(&v))))
    }

    /// Within gesture `key`: the track added (as the app's add buttons do), and named.
    fn add_track_in(&mut self, key: &str, kind: TrackKind2, name: Option<&str>) -> Result<TrackId, String> {
        let t = match kind {
            TrackKind2::Synth => {
                let i = self.studio.add_instrument(key)?;
                self.studio.instruments().get(i).map(|x| x.track).ok_or("the instrument was not added")?
            }
            TrackKind2::Roll => {
                let t = self.studio.add_roll_track(key, None)?;
                let mut tracks = self.projects.meta.tracks.clone();
                let mut s = settings::of(&tracks, t.0);
                (s.roll, s.roll_chords) = (true, true);
                settings::put(&mut tracks, t.0, s);
                self.projects.set_tracks(tracks);
                let mark = self.new_mark();
                self.mark_settings(key, mark)?;
                t
            }
            TrackKind2::Drums => {
                let kit = crate::model::drums::default_instrument(self.builtin.iter().map(|p| p.id.as_str()));
                self.studio.add_drum_track(key, kit)?
            }
        };
        if let Some(n) = name {
            self.studio.rename_track(key, t, n)?;
        }
        Ok(t)
    }

    // ---- patterns --------------------------------------------------------------------------

    fn agent_set_pattern(&mut self, track: &str, text: &str) -> Result<Reply, String> {
        let t = self.find_track(track)?;
        let r = self.set_pattern(t, text);
        // The inspector's editor shows the applied text again (made from the settings).
        self.pattern.editors.remove(&t);
        let name = self.studio.engine.session().track(t).map(|x| x.name.clone()).unwrap_or_default();
        match r {
            Err(PatternFail::Track(e)) => Err(e),
            Err(PatternFail::Text(e)) => Err(explain(text, &e)),
            Ok(None) => Ok(Reply::new(json!({"track": t.0, "name": name, "changed": false}), format!("{name}: that pattern is applied already"))),
            Ok(Some(n)) => {
                self.settle_agent();
                let clip = self.clip_of(t);
                let made = clip.map_or(0, |c| self.studio.generated_of(c).len());
                let what =
                    if text.trim().is_empty() { "pattern removed".to_string() } else { format!("pattern applied: {made} notes over {n} pass(es)") };
                Ok(Reply::new(json!({"track": t.0, "name": name, "changed": true, "passes": n, "notes": made}), format!("{name}: {what}")))
            }
        }
    }

    fn agent_get_pattern(&self, track: &str) -> Result<Reply, String> {
        let t = self.find_track(track)?;
        let s = settings::of(&self.projects.meta.tracks, t.0);
        let text = s.pattern.clone().unwrap_or_default();
        Ok(Reply::new(json!({"track": t.0, "pattern": s.pattern, "draft": s.code.filter(|c| Some(c) != s.pattern.as_ref())}), text))
    }

    // ---- song settings -----------------------------------------------------------------------

    fn agent_tempo(&mut self, bpm: Option<f64>) -> Result<Reply, String> {
        if let Some(b) = bpm {
            if !(super::edit::BPM_MIN..=super::edit::BPM_MAX).contains(&b) {
                return Err(format!("tempo {b}: from {} to {} bpm", super::edit::BPM_MIN, super::edit::BPM_MAX));
            }
            if (b - self.studio.bpm()).abs() > 1e-6 {
                self.studio.action("tempo", |s, k| s.set_tempo(k, b))?;
                self.tempo_text = super::fmt_bpm(b);
            }
        }
        let now = self.studio.bpm();
        Ok(Reply::new(json!({"bpm": now}), format!("{} bpm", super::fmt_bpm(now))))
    }

    fn agent_key(&mut self, key: Option<&str>) -> Result<Reply, String> {
        if let Some(k) = key {
            let (root, mode) = parse_key(k)?;
            if (root, mode.clone()) != self.studio.key() {
                let gk = self.studio.gesture("key");
                let r = self.studio.set_key(&gk, root, &mode).and_then(|()| self.rerender(&gk));
                self.studio.end_gesture();
                r?;
            }
        }
        let (root, mode) = self.studio.key();
        let text = crate::model::scales::key_text(root, &mode).to_lowercase();
        Ok(Reply::new(json!({"key": text, "root": root, "mode": mode}), text))
    }

    fn agent_bars(&mut self, bars: Option<i64>) -> Result<Reply, String> {
        if let Some(b) = bars {
            if !(1..=crate::model::bars::MAX_BARS).contains(&b) {
                return Err(format!("bars {b}: from 1 to {}", crate::model::bars::MAX_BARS));
            }
            let now = self.studio.bars();
            if b != now {
                let key = self.studio.gesture("bars");
                // Longer: the arrangement played on into the new bars (as ×2 does); shorter:
                // what starts past the new end goes (as −1 does).
                let r = if b > now { self.grow_in(&key, b) } else { self.cut_in(&key, b, false) };
                self.studio.end_gesture();
                r?;
                super::keep_the_beat(&self.player, &self.studio);
            }
        }
        let n = self.studio.bars();
        Ok(Reply::new(json!({"bars": n}), format!("{n} bars")))
    }

    fn agent_swing(&mut self, amount: Option<f64>) -> Reply {
        if let Some(a) = amount {
            let _ = self.update(super::Message::SetSwing(a as f32));
        }
        let s = f64::from(self.studio.swing());
        Reply::new(json!({"swing": s}), format!("swing {s:.2}"))
    }

    // ---- history -----------------------------------------------------------------------------

    fn agent_undo(&mut self, redo: bool) -> Result<Reply, String> {
        self.history_sync();
        let h = self.projects.history.as_ref().ok_or("this project has no history")?;
        let head = self.hist.head.clone().ok_or("nothing to undo")?;
        let (label, can) = h.read(|t| {
            if redo {
                let c = t.redo_child(&head);
                (c.and_then(|c| t.step(c)).map(|s| s.label.clone()), c.is_some())
            } else {
                (t.step(&head).map(|s| s.label.clone()), t.parent(&head).is_some())
            }
        });
        if !can {
            return Err(if redo { "nothing to redo".into() } else { "nothing to undo".into() });
        }
        self.status = None;
        let _ = self.update(if redo { super::Message::Redo } else { super::Message::Undo });
        if let Some((e, _)) = self.status.take().filter(|(e, _)| e.contains("damaged") || e.contains("missing")) {
            return Err(e);
        }
        // The step's track settings exactly, drafts too: the app keeps the editor's text over an
        // undo, but a project reopened unlike its step would start a new branch ("opened").
        if let Some(snap) = self.canvas.snapshot(self.studio.canvas_mark()) {
            let tracks = snap.tracks.clone();
            if tracks != self.projects.meta.tracks {
                self.projects.set_tracks(tracks);
                self.pattern.editors.clear();
            }
        }
        let label = label.unwrap_or_default();
        let what = if redo { "redid" } else { "undid" };
        Ok(Reply::new(json!({ what: label, "history": self.history_json() }), format!("{what}: {label}")))
    }

    fn history_json(&self) -> Value {
        let Some(h) = &self.projects.history else { return json!(null) };
        let head = self.hist.head.clone();
        h.read(|t| {
            let line = t.line();
            let mut redo = Vec::new();
            let mut at = head.clone();
            while let Some(c) = at.as_deref().and_then(|a| t.redo_child(a)).map(str::to_string) {
                if let Some(s) = t.step(&c) {
                    redo.push(s.label.clone());
                }
                if redo.len() > 1000 {
                    break;
                }
                at = Some(c);
            }
            // Forks: other lines leaving the current one (see `history::timeline`), oldest first.
            let rows = super::history::timeline::rows(t);
            let mut forks = Vec::new();
            for (i, r) in rows.iter().enumerate().rev() {
                if let super::history::timeline::Kind::Fork { steps } = r.kind {
                    let from = rows[i + 1..].iter().filter(|x| !x.is_fork()).count();
                    forks.push(json!({"from": from, "label": r.label, "steps": steps, "folded": r.folded, "time": r.time}));
                }
            }
            json!({
                "forks": forks,
                "position": line.len(),
                "steps": line.iter().map(|s| s.label.clone()).collect::<Vec<_>>(),
                "redo": redo,
                "can_undo": line.len() > 1,
                "can_redo": head.as_deref().is_some_and(|h| t.redo_child(h).is_some()),
            })
        })
    }

    fn agent_history(&self) -> Reply {
        let v = self.history_json();
        let mut text = String::new();
        let steps: Vec<&str> = v["steps"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let forks: Vec<&Value> = v["forks"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
        let fork_lines = |text: &mut String, at: usize| {
            for f in forks.iter().filter(|f| f["from"].as_u64() == Some(at as u64)) {
                let n = f["steps"].as_u64().unwrap_or(1);
                let more = match f["folded"].as_u64().unwrap_or(0) {
                    0 => String::new(),
                    k => format!(", {k} more one-step forks here"),
                };
                let _ = writeln!(
                    text,
                    "       \\_ fork: {} ({n} step{}{more}; kept, not on this line)",
                    f["label"].as_str().unwrap_or(""),
                    if n == 1 { "" } else { "s" }
                );
            }
        };
        for (i, s) in steps.iter().enumerate() {
            let here = if i + 1 == steps.len() { "  <- now" } else { "" };
            let _ = writeln!(text, "{:>3}  {s}{here}", i + 1);
            fork_lines(&mut text, i + 1);
        }
        for (i, s) in v["redo"].as_array().into_iter().flatten().filter_map(Value::as_str).enumerate() {
            let _ = writeln!(text, "{:>3}  {s}  (undone: redo brings it back)", steps.len() + i + 1);
            fork_lines(&mut text, steps.len() + i + 1);
        }
        Reply::new(v, text.trim_end().to_string())
    }

    // ---- state -------------------------------------------------------------------------------

    fn agent_state(&self) -> Reply {
        let (beats, unit) = self.studio.meter();
        let (root, mode) = self.studio.key();
        let m = &self.projects.meta;
        let tracks: Vec<Value> = self.music_tracks().iter().map(|(t, n)| self.track_json(*t, n)).collect();
        let v = json!({
            "project": {"id": m.id, "name": m.name, "agent": m.agent, "parent": m.lineage.as_ref().map(|l| l.parent_name.clone())},
            "tempo": self.studio.bpm(),
            "key": crate::model::scales::key_text(root, &mode).to_lowercase(),
            "swing": f64::from(self.studio.swing()),
            "bars": self.studio.bars(),
            "meter": format!("{beats}/{unit}"),
            "grid": m.grid,
            "shapes": m.shapes.len(),
            "sessions": self.sess.listed.len(),
            "tracks": tracks,
            "history": self.history_json(),
        });
        let mut text = format!(
            "{} ({}){}\n{} bpm · {} · {} bar(s) of {} · swing {:.2} · grid {}\n",
            m.name,
            m.id,
            if m.agent { " · an agent's project" } else { "" },
            super::fmt_bpm(self.studio.bpm()),
            v["key"].as_str().unwrap_or_default(),
            self.studio.bars(),
            v["meter"].as_str().unwrap_or_default(),
            self.studio.swing(),
            m.grid,
        );
        text.push_str("tracks:\n");
        for t in &tracks {
            let _ = writeln!(text, "  {}", track_line(t));
            if let Some(p) = t["pattern"].as_str() {
                let _ = writeln!(text, "      pattern: {}", one_line(p));
            }
            if let Some(p) = t["draft"].as_str() {
                let _ = writeln!(text, "      draft (not applied): {}", one_line(p));
            }
        }
        let h = &v["history"];
        let _ = write!(
            text,
            "history: step {} ({}){} · shapes {} · sessions {}",
            h["position"],
            h["steps"].as_array().and_then(|a| a.last()).and_then(Value::as_str).unwrap_or("-"),
            if h["can_redo"].as_bool() == Some(true) { ", redo possible" } else { "" },
            m.shapes.len(),
            self.sess.listed.len()
        );
        Reply::new(v, text)
    }

    // ---- render ------------------------------------------------------------------------------

    /// Track `t`'s notes as they play in the first pass: drawn, from shapes, from its pattern.
    fn notes_playing(&self, t: TrackId) -> Vec<(i64, i64, u8)> {
        let Some(clip) = self.clip_of(t) else { return Vec::new() };
        let total = self.studio.total_ticks();
        let mut out: Vec<(i64, i64, u8)> = self.studio.notes_of(clip).iter().map(|n| (n.start, n.length, n.pitch)).collect();
        out.extend(self.studio.rendered_notes_of(clip).iter().map(|(n, _)| (n.start, n.length, n.pitch)));
        out.extend(super::pattern::of_pass(&self.studio.generated_of(clip), 0, total).iter().map(|g| (g.start, g.length, g.pitch)));
        out.sort_unstable();
        out
    }

    /// Drum track `t`'s hits in the first pass (row, start), placed and from its pattern.
    fn hits_playing(&self, t: TrackId) -> Vec<(usize, i64)> {
        let total = self.studio.total_ticks();
        let map = self.studio.drum_map_of(t);
        let mut out = self.studio.drum_hits_of(t);
        if let Some(clip) = self.clip_of(t) {
            out.extend(
                super::pattern::of_pass(&self.studio.generated_of(clip), 0, total).iter().filter_map(|g| map.row_of(g.pitch).map(|r| (r, g.start))),
            );
        }
        out.sort_unstable();
        out
    }

    fn agent_render(&self, max_bars: i64) -> Reply {
        let bar = self.studio.ticks_per_bar().max(1);
        let beat = self.studio.ticks_per_beat().max(1);
        let bars = self.studio.bars();
        let shown = bars.min(max_bars.max(1));
        let (beats, unit) = self.studio.meter();
        let mut text = format!(
            "{} bpm · {} bars of {beats}/{unit}{} · notes as name@bar.beat.sixteenth/length-in-beats · drums one column a sixteenth\n",
            super::fmt_bpm(self.studio.bpm()),
            bars,
            if shown < bars { format!(" (the first {shown} shown)") } else { String::new() }
        );
        let mut tracks_json = Vec::new();
        for (t, name) in self.music_tracks() {
            let kind = self.kind_of(t);
            let muted = self.studio.muted(t);
            let _ = writeln!(text, "\n{} {name} ({kind}){}", t.0, if muted { " · muted" } else { "" });
            match kind {
                "drums" => {
                    let hits = self.hits_playing(t);
                    let (grid, rows) = drum_grid(&hits, bar, shown);
                    text.push_str(&grid);
                    tracks_json.push(json!({"id": t.0, "name": name, "kind": kind, "muted": muted, "hits": hits.len(), "rows": rows}));
                }
                "synth" | "roll" => {
                    let notes = self.notes_playing(t);
                    let mut per_bar = Vec::new();
                    for b in 0..shown {
                        let in_bar: Vec<String> = notes
                            .iter()
                            .filter(|n| n.0 >= b * bar && n.0 < (b + 1) * bar)
                            .map(|n| format!("{}@{}/{}", crate::model::scales::pitch_name(n.2), position(n.0, bar, beat), beats_of(n.1, beat)))
                            .collect();
                        if in_bar.is_empty() {
                            let _ = writeln!(text, "  bar {}: -", b + 1);
                        } else {
                            let more = in_bar.len().saturating_sub(NOTES_A_BAR);
                            let list = in_bar.iter().take(NOTES_A_BAR).cloned().collect::<Vec<_>>().join(" ");
                            let _ = writeln!(text, "  bar {}: {list}{}", b + 1, if more > 0 { format!(" … (+{more})") } else { String::new() });
                        }
                        per_bar.push(in_bar);
                    }
                    tracks_json.push(json!({"id": t.0, "name": name, "kind": kind, "muted": muted, "notes": notes.len(), "bars": per_bar}));
                }
                _ => {
                    let clips = self.studio.engine.session().track(t).map_or(0, |x| x.clips().len());
                    let _ = writeln!(text, "  {clips} audio clip(s)");
                    tracks_json.push(json!({"id": t.0, "name": name, "kind": kind, "muted": muted, "clips": clips}));
                }
            }
        }
        let v = json!({"bpm": self.studio.bpm(), "bars": bars, "shown": shown, "meter": format!("{beats}/{unit}"), "tracks": tracks_json});
        Reply::new(v, text.trim_end().to_string())
    }

    // ---- bounce ------------------------------------------------------------------------------

    fn agent_bounce(&mut self, out: &std::path::Path, passes: u32, tail: f64) -> Result<Reply, String> {
        if !(1..=super::export::MAX_REPEATS).contains(&passes) {
            return Err(format!("passes {passes}: from 1 to {}", super::export::MAX_REPEATS));
        }
        if !(0.0..=super::export::TAIL_SECS).contains(&tail) {
            return Err(format!("tail {tail}: from 0 to {} seconds", super::export::TAIL_SECS));
        }
        if out.extension().and_then(|e| e.to_str()).is_none_or(|e| !e.eq_ignore_ascii_case("wav")) {
            return Err(format!("{}: the bounce is a .wav file", out.display()));
        }
        self.render_wav(out, passes, tail)?;
        let mix = crate::cli::measure::measure(out)?;
        // Each track alone (the others silent), for its level in the mix.
        let others: Vec<(TrackId, String)> = self.music_tracks();
        let tmp = crate::tempdir::TempDir::new("tangents-bounce");
        let mut tracks = Vec::new();
        let kept = self.studio.silent.clone();
        for (t, name) in &others {
            if self.studio.muted(*t) {
                continue;
            }
            self.studio.silent = others.iter().map(|o| o.0).filter(|o| o != t).chain(kept.iter().copied()).collect();
            let path = tmp.join(format!("track-{}.wav", t.0));
            let r = self.render_wav(&path, passes, tail).and_then(|()| crate::cli::measure::measure(&path));
            self.studio.silent.clone_from(&kept);
            let m = r?;
            tracks.push((t.0, name.clone(), m));
        }
        self.studio.silent = kept;
        drop(tmp);
        let mut text = format!("wrote {}\n{}\n", out.display(), mix.line("mix"));
        for (_, name, m) in &tracks {
            let _ = writeln!(text, "{}", m.line(name));
        }
        let v = json!({
            "path": out.display().to_string(),
            "mix": mix.json(),
            "tracks": tracks.iter().map(|(id, name, m)| json!({"id": id, "name": name, "level": m.json()})).collect::<Vec<_>>(),
        });
        Ok(Reply::new(v, text.trim_end().to_string()))
    }

    /// The arrangement rendered offline to `path`, as the toolbar's export renders it.
    fn render_wav(&mut self, path: &std::path::Path, passes: u32, tail: f64) -> Result<(), String> {
        let free = super::audio::free_tracks(&self.studio, &self.projects.meta.tracks);
        let job = self.studio.export_job(path, passes, tail, &free)?;
        super::export::run_job(job, &std::sync::atomic::AtomicU32::new(0), &std::sync::atomic::AtomicBool::new(false))
    }
}

/// The app on project `id` of `store`, for an agent: devices are the caller's to keep shut
/// (see `isolation`). `write`: its history takes the steps (labelled "agent: …"); else nothing
/// is written (no history, and the caller never saves).
pub fn open_project(store: &crate::model::project::Store, id: &str, write: bool) -> Result<Tangents, String> {
    let (studio, meta) = super::Projects::load(store, id)?;
    let rev = studio.engine.revision;
    let mut p = super::Projects::new(Some(store.clone()), meta, rev);
    if !write {
        p.history = None;
    }
    let mut a = Tangents::with(studio, p);
    a.dialogs = false;
    a.agent_mode();
    if !write {
        // Its history read (for `state` and `history`), never written: nothing here edits.
        let h = crate::history::History::open(&store.dir(id));
        a.hist.head = h.read(|t| t.head().map(str::to_string));
        a.projects.history = Some(h);
    }
    Ok(a)
}

/// A new project named `name` in `store`, saved (an agent's project). Returns its file.
pub fn new_project(store: &crate::model::project::Store, name: &str) -> Result<crate::model::project::ProjectFile, String> {
    use crate::model::project::{ProjectFile, new_id, now};
    let studio = crate::studio::Studio::new_project()?;
    let mut meta = ProjectFile::new(new_id(), now());
    name.trim().clone_into(&mut meta.name);
    meta.swing = f64::from(studio.swing());
    meta.agent = true;
    let rev = studio.engine.revision;
    let mut a = Tangents::with(studio, super::Projects::new(Some(store.clone()), meta, rev));
    a.dialogs = false;
    a.projects.save(&mut a.studio)?;
    if let Some(h) = &a.projects.history {
        h.flush();
    }
    Ok(a.projects.meta.clone())
}

/// Checks a pattern for a drum track or an instrument without a project: what its first cycle
/// (bar) plays, or what is wrong and where.
pub fn check_pattern(text: &str, drums: bool) -> Result<Reply, String> {
    use crate::pattern::engine::Tone;
    use crate::pattern::time::Rat;
    let c = pattern::compile(text, drums).map_err(|e| explain(text, &e))?;
    let Some(c) = c else { return Ok(Reply::new(json!({"ok": true, "blank": true}), "ok: blank (applying it takes the pattern away)")) };
    let events: Vec<(f64, String)> = c
        .pattern
        .onsets(Rat::ZERO, Rat::ONE)
        .iter()
        .map(|h| {
            let v = match h.val.tone {
                Tone::Row(r) => ROWS.get(r.max(0.0) as usize).map_or_else(|| format!("{r}"), |n| (*n).to_string()),
                Tone::Pitch(p) => crate::model::scales::pitch_name(p.clamp(0.0, 127.0) as u8),
                Tone::Curve(x) => format!("x{x:+}"),
                Tone::Degree(d) => format!("{d}"),
                Tone::Bool(b) => format!("{b}"),
            };
            ((h.whole.0.to_f64() * 10000.0).round() / 10000.0, v)
        })
        .collect();
    let period = c.pattern.period().map(|p| p.to_f64());
    let list = events.iter().map(|(at, v)| format!("{v}@{at}")).collect::<Vec<_>>().join(" ");
    let repeats = period.map_or_else(|| "never repeats exactly (random)".to_string(), |p| format!("repeats every {p} bar(s)"));
    let text_out = format!(
        "ok: {} event(s) in the first bar, {repeats}{}
  {list}",
        events.len(),
        if c.uses_x { "; follows the drawn shapes (x)" } else { "" }
    );
    let v = json!({
        "ok": true,
        "kind": if drums { "drums" } else { "notes" },
        "events": events.iter().map(|(at, v)| json!({"at": at, "value": v})).collect::<Vec<_>>(),
        "period_bars": period,
        "uses_x": c.uses_x,
    });
    Ok(Reply::new(v, text_out))
}

/// A key as typed: a root (`c`, `f#`, `eb`) and a mode (`minor`, `dorian`; none: major).
pub fn parse_key(text: &str) -> Result<(u8, String), String> {
    let t = text.trim().to_lowercase();
    let (root, mode) = t.split_once(char::is_whitespace).map_or((t.as_str(), "major"), |(r, m)| (r, m.trim()));
    let pc = pattern::lower::note_pitch(root)
        .filter(|_| !root.chars().any(|c| c.is_ascii_digit()))
        .ok_or_else(|| format!("`{root}` is not a key's root (c, c#, db, … b)"))?;
    let mode = if mode == "maj" {
        "major"
    } else if mode == "min" {
        "minor"
    } else {
        mode
    };
    if !crate::model::scales::is_mode(mode) {
        return Err(format!("`{mode}` is not a mode (e.g. major, minor, dorian, phrygian, lydian, mixolydian, major pentatonic)"));
    }
    Ok(((pc.round() as i64).rem_euclid(12) as u8, mode.to_string()))
}

/// A pattern's error, with where it is: "unknown drum 'zz' … (line 1, column 4)" and a caret.
pub fn explain(text: &str, e: &pattern::Error) -> String {
    let (line, col) = pattern::line_col(text, e.at.start);
    let src = text.lines().nth(line - 1).unwrap_or_default();
    let width = text.get(e.at.clone()).map_or(1, |s| s.chars().count().max(1));
    format!("pattern: {} (line {line}, column {col})\n  {src}\n  {}{}", e.msg, " ".repeat(col - 1), "^".repeat(width))
}

/// `bar.beat.sixteenth` from 1 (ticks past a sixteenth: `+n`).
fn position(at: i64, bar: i64, beat: i64) -> String {
    let (b, in_bar) = (at / bar, at % bar);
    let (bt, in_beat) = (in_bar / beat, in_bar % beat);
    let (s, rest) = (in_beat / SIXTEENTH, in_beat % SIXTEENTH);
    let tail = if rest != 0 { format!("+{rest}") } else { String::new() };
    format!("{}.{}.{}{tail}", b + 1, bt + 1, s + 1)
}

/// Ticks as beats, shortest: "1", "0.5", "0.25".
fn beats_of(ticks: i64, beat: i64) -> String {
    let v = ticks as f64 / beat as f64;
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The drum grid: a line a used row, a column a sixteenth, `|` between bars; `x` a hit on the
/// step, `+` one off it. Also the rows' hits for JSON.
fn drum_grid(hits: &[(usize, i64)], bar: i64, bars: i64) -> (String, Vec<Value>) {
    let steps = (bar / SIXTEENTH).max(1);
    let mut text = String::new();
    let mut rows = Vec::new();
    for (row, name) in ROWS.iter().enumerate() {
        let mine: Vec<i64> = hits.iter().filter(|h| h.0 == row && h.1 < bars * bar).map(|h| h.1).collect();
        if mine.is_empty() {
            continue;
        }
        let mut line = format!("  {name:<4}|");
        for b in 0..bars {
            for s in 0..steps {
                let from = b * bar + s * SIXTEENTH;
                let c = if mine.contains(&from) {
                    'x'
                } else if mine.iter().any(|h| *h > from && *h < from + SIXTEENTH) {
                    '+'
                } else {
                    '.'
                };
                line.push(c);
            }
            line.push('|');
        }
        let _ = writeln!(text, "{line}");
        rows.push(json!({"row": name, "steps": mine.iter().map(|h| h / SIXTEENTH).collect::<Vec<_>>()}));
    }
    if rows.is_empty() {
        text.push_str("  (no hits)\n");
    }
    (text, rows)
}

/// A track in one line: "2 drums (drums) · tg-drums · 14 hits · pattern".
fn track_line(t: &Value) -> String {
    let mut parts = vec![format!("{} {} ({})", t["id"], t["name"].as_str().unwrap_or_default(), t["kind"].as_str().unwrap_or_default())];
    if let Some(i) = t["instrument"].as_str() {
        parts.push(i.to_string());
    }
    if let Some(k) = t["kit"].as_str() {
        parts.push(format!("kit {k}"));
    }
    if t["mute"].as_bool() == Some(true) {
        parts.push("muted".into());
    }
    for (k, label) in [
        ("notes", "notes"),
        ("shape_notes", "shape notes"),
        ("hits", "hits"),
        ("pattern_notes", "pattern notes"),
        ("shapes", "shapes"),
        ("clips", "clips"),
    ] {
        if let Some(n) = t[k].as_u64().filter(|n| *n > 0) {
            parts.push(format!("{n} {label}"));
        }
    }
    let fx: Vec<&str> = t["effects"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    if !fx.is_empty() {
        parts.push(format!("fx {}", fx.join(", ")));
    }
    let b = |k: &str| t["chain_b"][k].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    if t["chain_b"].is_object() {
        parts.push(format!("chain b ({}) {}", b("rows"), b("effects")).trim_end().to_string());
    }
    parts.join(" · ")
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_positions_and_errors_read_as_written() {
        assert_eq!(parse_key("C minor").unwrap(), (0, "minor".into()));
        assert_eq!(parse_key("f#").unwrap(), (6, "major".into()));
        assert_eq!(parse_key("eb dorian").unwrap(), (3, "dorian".into()));
        assert!(parse_key("h minor").is_err() && parse_key("c blah").is_err() && parse_key("c4 minor").is_err());
        assert_eq!(position(0, 3840, 960), "1.1.1");
        assert_eq!(position(3840 + 960 + 240, 3840, 960), "2.2.2");
        assert_eq!(position(10, 3840, 960), "1.1.1+10");
        assert_eq!(beats_of(480, 960), "0.5");
        assert_eq!(beats_of(960, 960), "1");
        let e = pattern::compile("bd zz", true).err().unwrap();
        assert_eq!(
            explain("bd zz", &e),
            "pattern: unknown drum 'zz': bd sd rim cp lt mt ht hh oh rd cr tb sh cb (line 1, column 4)\n  bd zz\n     ^^"
        );
        let (g, rows) = drum_grid(&[(0, 0), (0, 1920), (1, 960), (1, 3840 + 100)], 3840, 2);
        assert_eq!(g, "  bd  |x.......x.......|................|\n  sd  |....x...........|+...............|\n");
        assert_eq!(rows.len(), 2);
    }
}
