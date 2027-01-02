//! The toolbar's export. (The session record that was here is now session recording, see
//! `sessions`.)
//!
//! **Export**: the arrangement rendered offline to a 24-bit WAV, `repeats` times as playback
//! loops it (one-shots that keep playing and bar-locked loops go on across the passes, effects
//! ring over the seams), then a tail until silence (at most [`TAIL_SECS`]). Everything live
//! playing applies goes in: shuffle, stretches, the chord field's chord, tracks whose own sound is
//! off. It renders on a thread of its own, with its progress in the popup and a cancel.
//!
//! **What** ([`What`]): the arrangement, as above (with a part playing, that part over it: whole
//! cycles of both); or a part or a structure chosen here, whether it plays or not, `repeats`
//! times from its start, the arrangement looping under it as it does live. It ends with the
//! last repeat, wherever the arrangement is then.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::artifacts::{self, Artifact, ArtifactKind};
use crate::model::chords::{self, Maps};
use super::chord_auto::SetAt;
use crate::model::chord_params::Over;
use crate::model::depth::Voiced;
use crate::model::sections::{self, Run, Section, Turns};
use crate::model::structures::Line;
use crate::state::Popup;
use crate::ui::menu::{self, caption};
use crate::ui::theme;
use iced::widget::{column, row, space, text};
use iced::{Alignment, Element, Length, Task};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::{NoteSounds, PitchChange, PitchLead, PitchMap};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The longest tail after an export's last pass, in seconds.
pub const TAIL_SECS: f64 = 10.0;
/// The most repeats an export takes.
pub const MAX_REPEATS: u32 = 64;

/// What a mixdown renders (see the module notes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum What {
    #[default]
    Arrangement,
    Part,
    Structure,
}

#[derive(Clone, Debug)]
pub enum ExportMsg {
    What(What),
    /// Which part (a progression row too) or structure.
    Which(Line),
    /// The repeats stepper: one more or one less.
    Repeats(i32),
    /// "create mixdown…": the save dialog.
    Export,
    /// Where to (none: the dialog was cancelled).
    To(Option<PathBuf>),
    Cancel,
}

/// A mixdown rendering on its thread.
pub struct Job {
    name: String,
    /// Where it goes, and the part playing in it (recorded when it is done).
    path: PathBuf,
    part: Option<String>,
    /// Progress, in thousandths.
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    done: Arc<Mutex<Option<Result<(), String>>>>,
}

pub struct ExportState {
    pub repeats: u32,
    pub what: What,
    /// The part (or row) and the structure last chosen (gone: the first there is).
    part: Option<Line>,
    structure: Option<Line>,
    pub job: Option<Job>,
    /// Shows a mixdown's file (from its marker on the history's timeline; see `reveal`).
    pub opener: super::reveal::Opener,
}

impl Default for ExportState {
    fn default() -> ExportState {
        ExportState { repeats: 1, what: What::Arrangement, part: None, structure: None, job: None, opener: super::reveal::Opener::default() }
    }
}

impl ExportState {
    /// Whether something runs that the popup shows moving.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
}

/// Runs `job` to its end on this thread, unless `cancel` says stop (the part file goes then).
pub fn run_job(mut job: soundcraft_engine::io::Bounce, progress: &AtomicU32, cancel: &AtomicBool) -> Result<(), String> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("mixdown cancelled".into());
        }
        match job.step(|| false) {
            Ok(Some(_)) => return Ok(()),
            Ok(None) => progress.store((job.progress() * 1000.0) as u32, Ordering::Relaxed),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// `m:ss`.
fn clock(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A part's mixdown plan: the maps the tracks start from, their single notes, the changes.
type Plan = (Vec<(TrackId, PitchMap)>, Vec<(TrackId, Arc<NoteSounds>)>, Vec<PitchChange>);

/// Which part `s` is (none: a progression row, see `sections::ROW_PART`).
fn part_id(s: &Section) -> Option<u64> {
    (s.id != super::sections::ROW_PART).then_some(s.id)
}

impl Tangents {
    pub(super) fn export_msg(&mut self, m: ExportMsg) -> Task<Message> {
        match m {
            ExportMsg::What(w) => self.export.what = w,
            ExportMsg::Which(l) => match l {
                Line::Structure(_) => self.export.structure = Some(l),
                _ => self.export.part = Some(l),
            },
            ExportMsg::Repeats(d) => {
                self.export.repeats = (i64::from(self.export.repeats) + i64::from(d)).clamp(1, i64::from(MAX_REPEATS)) as u32;
            }
            ExportMsg::Export => {
                if self.export.job.is_some() {
                    return Task::none();
                }
                let name = format!("{}.wav", self.projects.meta.name.trim().trim_matches(['/', '\\', ':']));
                let mut dialog = rfd::AsyncFileDialog::new().set_title("create mixdown").set_file_name(name).add_filter("wav", &["wav"]);
                if let Some(dir) = self.prefs_dir() {
                    dialog = dialog.set_directory(dir);
                }
                return Task::perform(dialog.save_file(), |f| Message::Export(ExportMsg::To(f.map(|f| f.path().to_path_buf()))));
            }
            ExportMsg::To(None) => {}
            ExportMsg::To(Some(path)) => {
                let r = self.start_export(&path);
                self.report(r);
            }
            ExportMsg::Cancel => {
                if let Some(j) = &self.export.job {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            }
        }
        Task::none()
    }

    /// The folder last exported to, if any.
    pub(super) fn prefs_dir(&self) -> Option<PathBuf> {
        self.projects.store.as_ref().and_then(|s| s.prefs().export_dir).map(PathBuf::from).filter(|d| d.is_dir())
    }

    pub(super) fn remember_dir(&mut self, path: &Path) {
        let Some(dir) = path.parent() else { return };
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.export_dir = Some(dir.to_string_lossy().into_owned());
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// Starts the export to `path` on a thread of its own.
    pub(super) fn start_export(&mut self, path: &Path) -> Result<(), String> {
        if self.export.job.is_some() {
            return Err("a mixdown is already being made".into());
        }
        self.remember_dir(path);
        let free = super::audio::free_tracks(&self.studio, &self.projects.meta.tracks);
        let chosen = self.mixdown_chosen()?;
        let part = chosen.clone().map(|s| (s, 0, true)).or_else(|| self.mixdown_part());
        let (passes, body) = match &chosen {
            Some(s) => self.chosen_passes(s),
            None => (part.as_ref().map_or(self.export.repeats, |(_, loops, _)| loops.saturating_mul(self.export.repeats)), None),
        };
        // Controllers on shapes play where they are now, all along (see `shape_live`): rendered
        // as a dry run, the document untouched.
        let mut job = match self.live_mixdown_auto() {
            Some(auto) => {
                let dry = self.studio.engine.dry_begin();
                let key = self.studio.gesture("mixdown");
                let r = self.render_with(&key, &auto);
                self.studio.end_gesture();
                let job = r.and_then(|()| self.studio.export_job(path, passes, TAIL_SECS, &free));
                let _ = self.studio.engine.dry_end(dry);
                job?
            }
            None => self.studio.export_job(path, passes, TAIL_SECS, &free)?,
        };
        if let Some(samples) = body {
            job = job.with_body(samples);
        }
        let part_name = part.as_ref().map(|p| p.0.name.clone());
        // (What plays: chosen here, or playing with the song.)
        let line = if chosen.is_some() { self.mixdown_line() } else { self.row_driving() };
        let run = part.as_ref().map(|(s, _, _)| (self.line_run(line, s), part_id(s)));
        if let Some((run, id)) = &run {
            let (init, notes, changes) = self.chord_plan(run, *id, passes);
            job = job.with_pitch_plan(&init, changes).with_pitch_notes(notes);
        } else if self.chord_curves() {
            // The chord chosen by hand, its settings stepping under it (see `chord_auto`).
            let hold = Run { steps: vec![sections::Step { at: 0.0, sound: self.hand_sounding() }], beats: 1e9, anchor: 0.0, turns: Turns::new() };
            let (init, notes, changes) = self.chord_plan(&hold, None, passes);
            job = job.with_pitch_plan(&init, changes).with_pitch_notes(notes);
        }
        let pass = self.studio.samples_at(self.studio.total_ticks()) as f64;
        job = job.with_pitch_depth(self.projects.meta.chords.depth.now());
        if let Some((run, id)) = &run {
            let beats = body.map_or(f64::from(passes) * self.loop_beats(), |n| n as f64 / self.samples_per_beat().max(1.0));
            job = job.with_mod_parts(&self.parts_plan(run, *id, beats), pass);
        }
        let (progress, cancel, done) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
        let (p, c, d) = (Arc::clone(&progress), Arc::clone(&cancel), Arc::clone(&done));
        std::thread::Builder::new()
            .name("export".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_job(job, &p, &c)))
                    .unwrap_or_else(|_| Err("the mixdown failed unexpectedly".into()));
                *d.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
            })
            .map_err(|e| e.to_string())?;
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        self.export.job = Some(Job { name, path: path.to_path_buf(), part: part_name, progress, cancel, done });
        Ok(())
    }

    /// Upkeep: a finished mixdown says so, and is recorded (see [`Self::record_mixdown`]).
    pub(super) fn export_tick(&mut self) -> Task<Message> {
        if let Some(j) = &self.export.job {
            let done = j.done.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(r) = done {
                let (name, path, part) = (j.name.clone(), j.path.clone(), j.part.clone());
                self.export.job = None;
                match r {
                    Ok(()) => {
                        self.record_mixdown(&path, part, None);
                        self.status = Some((format!("mixdown created: {name}"), std::time::Instant::now()));
                    }
                    Err(e) => self.report(Err(e)),
                }
            }
        }
        Task::none()
    }

    /// A mixdown written to `path`, part `part` playing in it: one of the project's artifacts,
    /// a marker on its history's timeline at the step it is on now (see `model::artifacts`).
    /// `seconds`: its length (none: read from the file, a WAV).
    pub(super) fn record_mixdown(&mut self, path: &Path, part: Option<String>, seconds: Option<f64>) {
        self.history_sync();
        let a = Artifact {
            id: crate::history::new_step_id(),
            kind: ArtifactKind::Mixdown,
            path: std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned(),
            created: crate::model::project::now(),
            seconds: seconds.or_else(|| artifacts::wav_seconds(path)).unwrap_or(0.0),
            part,
            step: self.hist.head.clone(),
        };
        self.projects.add_artifact(a);
    }

    /// The parts (and progression rows) or the structures there are to choose from.
    pub(super) fn mixdown_choices(&self) -> Vec<(Line, String)> {
        let meta = &self.projects.meta;
        let some = |l: &(Line, String)| self.line_section(l.0).is_some();
        match self.export.what {
            What::Arrangement => Vec::new(),
            What::Part => {
                let parts = meta.sections.iter().map(|s| (Line::Part(s.id), s.name.clone()));
                parts.chain(meta.progressions.iter().map(|r| (Line::Row(r.id), r.name.clone()))).filter(some).collect()
            }
            What::Structure => meta.structures.iter().map(|s| (Line::Structure(s.id), s.name.clone())).filter(some).collect(),
        }
    }

    /// Which of them is chosen.
    fn mixdown_line(&self) -> Option<Line> {
        let of = if self.export.what == What::Structure { self.export.structure } else { self.export.part };
        let all = self.mixdown_choices();
        of.filter(|l| all.iter().any(|a| a.0 == *l)).or(all.first().map(|a| a.0))
    }

    /// The part or structure chosen here to render (none: the arrangement).
    fn mixdown_chosen(&self) -> Result<Option<Section>, String> {
        let none = match self.export.what {
            What::Arrangement => return Ok(None),
            What::Part => "there is no part to mix down yet",
            What::Structure => "there is no structure to mix down yet",
        };
        self.mixdown_line().and_then(|l| self.line_section(l)).map(Some).ok_or_else(|| none.into())
    }

    /// The arrangement loops that `repeats` times `s` take, and their length in samples where
    /// they end before the last loop does.
    fn chosen_passes(&self, s: &Section) -> (u32, Option<i64>) {
        let beats = s.beats * f64::from(self.export.repeats);
        let passes = (beats / self.loop_beats().max(1e-9) - 1e-6).ceil().max(1.0);
        let whole = (passes * self.loop_beats() - beats).abs() < 1e-6;
        let samples = (beats * self.samples_per_beat()).round() as i64;
        (passes as u32, (!whole).then_some(samples))
    }

    /// The part a mixdown plays, while one plays (or is coming): it, the arrangement loops one
    /// whole cycle of it takes, and whether the part ends with them (see
    /// `model::sections::mixdown_loops`).
    pub(super) fn mixdown_part(&self) -> Option<(Section, u32, bool)> {
        // (A progression row or a structure playing is mixed down as a part is: see `super_matrix`.)
        let s = match self.part_playing() {
            Some(id) => self.projects.meta.sections.iter().find(|s| s.id == id)?.clone(),
            None => self.line_section(self.row_driving()?)?,
        };
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let arrangement = self.loop_beats();
        let (loops, whole) = sections::mixdown_loops(s.beats, arrangement, self.studio.ticks_per_bar() as f64 / tpq);
        Some((s, loops, whole))
    }

    /// [`Self::chord_plan`] of part `s` alone.
    #[cfg(test)]
    pub(super) fn part_plan(&mut self, s: &Section, passes: u32) -> Plan {
        self.chord_plan(&Run::of(s, 0.0), part_id(s), passes)
    }

    /// `s`, which is what `line` plays, from the mixdown's start.
    fn line_run(&self, line: Option<Line>, s: &Section) -> Run {
        Run { turns: line.map(|l| self.line_turns(l)).unwrap_or_default(), ..Run::of(s, 0.0) }
    }

    /// [`Self::chord_plan`] of `line`, laid out as `s`.
    #[cfg(test)]
    pub(super) fn line_plan(&mut self, line: Line, s: &Section, passes: u32) -> Plan {
        let run = self.line_run(Some(line), s);
        self.chord_plan(&run, part_id(s), passes)
    }

    /// The sample of a mixdown `beat` beats from its start, round the arrangement as it loops.
    fn rendered_at(&self, beat: f64) -> i64 {
        self.studio.samples_on((0, self.studio.total_ticks()), 0, beat)
    }

    /// Which song part plays from which sample over `beats` beats of `run` (part `part`'s own, or
    /// a structure's with its turns), as `mod_part_tick` tells the live mixer.
    fn parts_plan(&self, run: &Run, part: Option<u64>, beats: f64) -> Vec<(i64, Option<u64>)> {
        let mut out = vec![(0, part.or_else(|| run.turn_at(0.0).map(|t| t.0)))];
        let mut b = 0.0;
        while let Some(next) = run.next_turn(b).filter(|n| *n < beats - 1e-6 && *n > b) {
            b = next;
            out.push((self.rendered_at(b), run.turn_at(b).map(|t| t.0)));
        }
        out
    }

    /// A run of chords (part `part`'s, a row's, a structure's, or a chord held) over `passes`
    /// loops of the arrangement, from its first step at the mixdown's start: the maps every
    /// instrument track starts from (and its single notes over them, at a transposition depth:
    /// see `model::depth`), and each change after, on the sample the player would be told it (see
    /// `Studio::samples_on`, as `app::sections` tells the live table), counted straight on across
    /// the loops.
    /// The steps of the chord settings that rows move (see `chord_auto`) are in it, each a change
    /// with no lead-in.
    fn chord_plan(&mut self, run: &Run, part: Option<u64>, passes: u32) -> Plan {
        let beats = f64::from(passes.max(1)) * self.loop_beats();
        let spb = self.samples_per_beat().max(1.0);
        let mixed = |m: &Maps| PitchMap { weak: m.weak, strong: m.strong };
        let (mut init, mut notes) = (Vec::new(), Vec::new());
        let mut changes = Vec::new();
        let mut was: HashMap<TrackId, Voiced> = HashMap::new();
        let field = self.projects.meta.chords.clone();
        let mut came = 0.0;
        let told = self.chords.over;
        let moments = self.with_steps(sections::changes(run, beats), (run, part), beats);
        for (i, (b, sound, over, chord)) in moments.into_iter().enumerate() {
            let at = self.rendered_at(b);
            self.chords.over = over;
            // Its lead-in, as the live player is told it: back from the change, never past the
            // change before.
            let keep = self.sections.sounding.replace(sound);
            let window = chords::lead_window(self.chord_set().lead_beats(), b - came, spb).filter(|_| i > 0 && chord);
            came = b;
            let want: Vec<(TrackId, Voiced, u16)> = self.wanted_maps().into_iter().map(|(t, m)| (t, m, self.lead_scale(t))).collect();
            self.sections.sounding = keep;
            for (t, m, scale) in want {
                if i == 0 {
                    init.push((t, mixed(&m.maps)));
                    notes.extend(m.notes.clone().map(|n| (t, n)));
                } else if was.get(&t) != Some(&m) {
                    let lead = window.map(|(len, steps)| PitchLead { from: at - len, steps, scale, held: field.lead_held });
                    changes.push(PitchChange { at, track: t, maps: mixed(&m.maps), notes: m.notes.clone(), lead });
                }
                was.insert(t, m);
            }
        }
        self.chords.over = told;
        (init, notes, changes)
    }

    /// `chords` (beats from the start, what sounds from there) with the chord settings as the
    /// rows have them at each, and the steps between: (beat, what sounds, the settings, whether
    /// the chord changes there).
    fn with_steps(
        &self,
        chords: Vec<(f64, sections::Sounding)>,
        (run, part): (&Run, Option<u64>),
        beats: f64,
    ) -> Vec<(f64, sections::Sounding, Over, bool)> {
        let place = |b: f64| SetAt { beat: b, part: part.map(|id| (id, b)).or_else(|| run.turn_at(b)) };
        let mut out = Vec::new();
        for (i, (b, sound)) in chords.iter().enumerate() {
            let end = chords.get(i + 1).map_or(beats, |c| c.0);
            let mut over = self.over_at(place(*b + 1e-6), true);
            out.push((*b, sound.clone(), over, true));
            let mut at = *b;
            loop {
                // As far as this turn goes: the next part has its own rows.
                let turn = run.next_turn(at).filter(|t| *t < end - 1e-6);
                let to = turn.unwrap_or(end);
                while let Some((d, next)) = self.next_step(place(at), &over, to - at - 1e-6) {
                    at += d;
                    over = next;
                    out.push((at, sound.clone(), over, false));
                }
                let Some(t) = turn else { break };
                at = t;
                let next = self.over_at(place(t + 1e-6), true);
                if next != over {
                    over = next;
                    out.push((at, sound.clone(), over, false));
                }
            }
        }
        out
    }

    // ---- view -------------------------------------------------------------------------------

    /// The mixdown's length: bars and time (the passes; with a part, its whole cycles).
    fn export_length(&self) -> String {
        let (start, end) = self.studio.loop_range();
        let rate = self.studio.engine.session().sample_rate.as_f64().max(1.0);
        match self.mixdown_chosen() {
            Err(none) => return none,
            Ok(None) => {}
            Ok(Some(s)) => {
                let beats = s.beats * f64::from(self.export.repeats);
                let bar = self.studio.ticks_per_bar() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
                let time = clock(beats * self.samples_per_beat() / rate);
                return format!("{} · {time} + tail", super::super_structures::bars(beats, bar));
            }
        }
        let part = self.mixdown_part();
        let loops = part.as_ref().map_or(1, |p| p.1);
        let n = loops.saturating_mul(self.export.repeats);
        let time = clock((end - start) as f64 / rate * f64::from(n));
        let bars = self.studio.bars() * i64::from(n);
        match part {
            None => format!("{bars} bars · {time} + tail"),
            Some((s, loops, whole)) => {
                let what = if whole { "whole cycles" } else { "cut at the cap" };
                let kind = if part_id(&s).is_some() { "part " } else { "" };
                format!("{kind}{} · {loops} loops a cycle ({what}) · {bars} bars · {time} + tail", s.name.to_lowercase())
            }
        }
    }

    /// The export popup.
    pub(super) fn export_panel(&self) -> Element<'_, Message> {
        let msg = Message::Export;
        let repeats = row![
            caption("repeats"),
            space().width(Length::Fill),
            crate::ui::controls::stepper(self.export.repeats.to_string(), 28.0, Some(msg(ExportMsg::Repeats(-1))), Some(msg(ExportMsg::Repeats(1))))
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let what = |w: What, words: &str| (words.to_string(), self.export.what == w, Some(msg(ExportMsg::What(w))));
        let what = crate::ui::controls::group(vec![what(What::Arrangement, "arrangement"), what(What::Part, "part"), what(What::Structure, "structure")]);
        let chosen = self.mixdown_line();
        let which = self.mixdown_choices().into_iter().map(|(l, name)| {
            let on = chosen == Some(l);
            let words = text(name).type_size(theme::CAPTION).wrapping(text::Wrapping::None);
            iced::widget::button(words).padding([1, 6]).style(crate::ui::controls::toggle_style(on)).on_press(msg(ExportMsg::Which(l))).into()
        });
        let which = iced::widget::Row::with_children(which).spacing(2).wrap().vertical_spacing(2);
        let length = text(self.export_length()).type_size(theme::CAPTION).color(theme::text_faint());
        let action: Element<'_, Message> = match &self.export.job {
            Some(j) => row![
                text(format!("rendering {}%", j.progress.load(Ordering::Relaxed) / 10)).type_size(theme::CAPTION).color(theme::text_dim()),
                space().width(Length::Fill),
                crate::ui::controls::action("cancel", Some(msg(ExportMsg::Cancel))),
            ]
            .align_y(Alignment::Center)
            .into(),
            None => row![space().width(Length::Fill), crate::ui::controls::primary("create mixdown…", self.mixdown_chosen().is_ok().then(|| msg(ExportMsg::Export)))].into(),
        };
        menu::panel(column![caption("create mixdown"), what, which, repeats, length, action].spacing(10).padding(6).width(240))
    }

    /// Whether the export popup is open.
    pub(super) fn export_open(&self) -> bool {
        self.view.popup == Some(Popup::Export)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::roll::tests_support::app;
    use crate::model::notes::NoteKey;
    use std::time::{Duration, Instant};

    fn wait_export(a: &mut Tangents) {
        let until = Instant::now() + Duration::from_secs(60);
        while a.export.job.is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
            let _ = a.export_tick();
        }
        assert!(a.export.job.is_none(), "the export finished");
    }

    fn w_secs(path: &std::path::Path) -> f64 {
        let (w, rate) = crate::recording::read_wav(path).unwrap();
        w[0].len() as f64 / f64::from(rate)
    }

    #[test]
    fn exports_render_the_repeats_and_a_tail_off_the_ui_thread() {
        let mut a = app();
        a.studio.action("note", |s, k| s.add_note(k, &NoteKey { pitch: 60, start: 0, length: 480 })).unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        let dir = crate::tempdir::TempDir::new("tangents-export");
        std::fs::create_dir_all(&dir).unwrap();
        let (start, end) = a.studio.loop_range();
        let pass = (end - start) as usize;
        let mut lens = Vec::new();
        for repeats in [1, 3] {
            a.export.repeats = 1;
            let _ = a.update(Message::Export(ExportMsg::Repeats(repeats - 1)));
            let path = dir.join(format!("r{repeats}.wav"));
            let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
            wait_export(&mut a);
            let (w, _) = crate::recording::read_wav(&path).unwrap();
            lens.push(w[0].len());
            assert!(a.status.as_ref().is_some_and(|s| s.0 == format!("mixdown created: r{repeats}.wav")));
            // Recorded: its path, its length from the file, no part playing.
            let m = a.projects.meta.artifacts.last().unwrap();
            assert_eq!((m.kind, m.part.as_deref()), (ArtifactKind::Mixdown, None));
            assert_eq!(std::path::Path::new(&m.path), std::path::absolute(&path).unwrap());
            assert!((m.seconds - w_secs(&path)).abs() < 1e-6 && m.seconds > 0.0);
            assert_eq!(m.step, a.hist.head);
        }
        assert_eq!(a.projects.meta.artifacts.len(), 2, "one a mixdown");
        let quiet = 24_000;
        assert!(lens[0] >= pass + quiet && lens[0] <= pass + 480_000 + 2048, "{lens:?}");
        assert!(lens[1] >= 3 * pass + quiet && lens[1] <= 3 * pass + 480_000 + 2048, "{lens:?}");
        assert_eq!(lens[1] - lens[0], 2 * pass, "two more passes, the same tail");
        // Clamped.
        let _ = a.update(Message::Export(ExportMsg::Repeats(-100)));
        assert_eq!(a.export.repeats, 1);
        let _ = a.update(Message::Export(ExportMsg::Repeats(100)));
        assert_eq!(a.export.repeats, MAX_REPEATS);
        // Cancelled: no file, said so.
        let path = dir.join("cancel.wav");
        let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
        let _ = a.update(Message::Export(ExportMsg::Cancel));
        wait_export(&mut a);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A code pattern twice as long as the arrangement: an export of two repeats plays its
    /// first pass, then its second (degree 7, an octave up: twice the zero crossings), then
    /// the first again.
    #[test]
    fn exports_play_a_long_patterns_passes_in_turn() {
        use crate::app::pattern::PatternMsg;
        use iced::widget::text_editor::{Action, Edit};
        let mut a = app();
        let t = a.studio.synth;
        let bars = a.studio.bars() as usize;
        let text = format!("<{}{}>", "0 ".repeat(bars), "7 ".repeat(bars).trim_end());
        let _ = a.update(Message::Pattern(PatternMsg::Edit(t.0, Action::Edit(Edit::Paste(std::sync::Arc::new(text))))));
        let _ = a.update(Message::Pattern(PatternMsg::Apply(t.0)));
        assert_eq!(a.studio.pattern_passes, vec![(t, 2)]);
        let _ = a.update(Message::Tick(Instant::now()));
        let dir = crate::tempdir::TempDir::new("tangents-evolve");
        std::fs::create_dir_all(&dir).unwrap();
        a.export.repeats = 1;
        let _ = a.update(Message::Export(ExportMsg::Repeats(2)));
        assert_eq!(a.export.repeats, 3);
        let path = dir.join("evolve.wav");
        let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
        wait_export(&mut a);
        let (w, _) = crate::recording::read_wav(&path).unwrap();
        let (start, end) = a.studio.loop_range();
        let pass = (end - start) as usize;
        // The middle of each pass's first bar.
        let bar = a.studio.samples_at(a.studio.ticks_per_bar()) as usize;
        let crossings = |k: usize| {
            let from = k * pass + bar / 4;
            let x = &w[0][from..from + bar / 2];
            x.windows(2).filter(|p| (p[0] < 0.0) != (p[1] < 0.0)).count() as f64
        };
        let (c0, c1, c2) = (crossings(0), crossings(1), crossings(2));
        assert!(c0 > 10.0, "the first pass sounds: {c0}");
        assert!((c1 / c0 - 2.0).abs() < 0.3, "the second pass an octave up: {c0} {c1}");
        assert!((c2 / c0 - 1.0).abs() < 0.15, "the third is the first again: {c0} {c2}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Without a part playing, a mixdown is the plain export, bit for bit (parts kept in the
    /// project change nothing); with one, as many loops as a whole cycle takes, each loop
    /// under its own stretch of the progression.
    #[test]
    fn a_mixdown_plays_a_whole_cycle_of_the_part_and_nothing_else_changes_without_one() {
        use crate::app::sections::SectionMsg;
        use crate::model::chords::{Kind, Pick, Timing};
        use crate::model::sections::{Section, Sounding, Step};
        let mut a = app();
        let r = a.studio.action("bars", |s, k| s.set_bars(k, 1));
        a.report(r);
        let _ = a.update(Message::SetRoot(0));
        let _ = a.update(Message::SetMode("major".into()));
        a.studio
            .action("notes", |s, k| {
                for pitch in [60, 64, 67] {
                    s.add_note(k, &NoteKey { pitch, start: 0, length: 1920 })?;
                }
                Ok(())
            })
            .unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        let dir = crate::tempdir::TempDir::new("tangents-mixdown-part");
        std::fs::create_dir_all(&dir).unwrap();
        let render = |a: &mut Tangents, name: &str| {
            let path = dir.join(name);
            let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
            wait_export(a);
            std::fs::read(&path).unwrap()
        };
        let plain = render(&mut a, "plain.wav");
        // The export as it was made before parts: the studio's job, run as is.
        let path = dir.join("direct.wav");
        let free = crate::app::audio::free_tracks(&a.studio, &a.projects.meta.tracks);
        let job = a.studio.export_job(&path, 1, TAIL_SECS, &free).unwrap();
        run_job(job, &AtomicU32::new(0), &AtomicBool::new(false)).unwrap();
        let direct = std::fs::read(&path).unwrap();
        assert_eq!(plain, direct, "no part: the export as before");
        let chord = |d: usize| Sounding { pick: Some(Pick { degree: d, kind: Kind::Triad, mode: None, abs: None }), root: 0, mode: "major".into(), own: None };
        let part = Section { id: 1, name: "A".into(), beats: 8.0, steps: vec![Step { at: 0.0, sound: chord(0) }, Step { at: 4.0, sound: chord(4) }] };
        a.projects.set_sections(vec![part]);
        assert_eq!(render(&mut a, "kept.wav"), plain, "a part kept, not playing: the same");
        let mut field = a.projects.meta.chords.clone();
        field.timing = Timing::Now;
        a.projects.set_chords(field);
        a.sections.fake = Some(0);
        let _ = a.update(Message::Section(SectionMsg::Play(1)));
        assert_eq!(a.mixdown_part().map(|p| (p.1, p.2)), Some((2, true)));
        let _ = render(&mut a, "part.wav");
        let (w, _) = crate::recording::read_wav(&dir.join("part.wav")).unwrap();
        let (p, _) = crate::recording::read_wav(&dir.join("plain.wav")).unwrap();
        let (start, end) = a.studio.loop_range();
        let pass = (end - start) as usize;
        assert!(w[0].len() >= 2 * pass && w[0].len() >= p[0].len() + pass - 2048, "two loops: {} vs {pass}", w[0].len());
        // The middle of each loop: I, then V (C E G against B D G: other zero crossings).
        let crossings = |x: &[f32]| x.windows(2).filter(|q| (q[0] < 0.0) != (q[1] < 0.0)).count();
        let mid = |k: usize| &w[0][k * pass + pass / 4..k * pass + pass / 2];
        assert_eq!(&w[0][..pass / 2], &p[0][..pass / 2], "the first loop is under I: as written");
        assert_ne!(crossings(mid(0)), crossings(mid(1)), "the second under V");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

