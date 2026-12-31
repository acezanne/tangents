//! The events lane's curves: every bound control's change (`app::bind`; with auto-automate on
//! or off) by its targets, and the devices' controller data (control change but the pedal,
//! pitch bend, aftertouch; see `tap`) by its source. Each is a curve of travel against capture
//! beats, thinned and capped (`model::events::Curves`).
//!
//! **Apply.** The menu's "controls → automation" and "controllers → automation" keep the loop's
//! curves as auto-automate keeps a loop (`autoauto::put_loop_takes`: a curve and a row cycling
//! the loop's length on the same targets, replacing an earlier auto-automate take there; one
//! undo step). Controller data reaches targets through the matrix rows that read its source:
//! data no row reads is shown (dimmer) but not applied. Its raw value goes on the row's targets
//! (the row's own range and transformers are not applied to it). Gamepads are not kept yet.
//!
//! **While a part plays** the menu offers instead where the curves go: tied to that part, a new
//! part of the loop's chords with the curves tied to it, or global (see `model::matrix::Row::parts`).

use super::super::autoauto::LoopTake;
use super::super::{Message, Tangents};
use super::Cat;
use crate::controls::{Control, MidiWhat};
use crate::model::autoauto::{self as aa, Capture, Region};
use crate::model::events::{Curve, CurvePoint, VALUE_EPS};
use crate::model::matrix::{Cycle, Target, What};

/// A press after a pause keeps the value held up to it this long before (beats).
const HOLD: f64 = 1.0 / 32.0;

/// A bound control's axes and their values before its message is handled.
pub type Before = Vec<(Vec<Target>, f32)>;

/// The parameters `takes` move.
fn moved(takes: &[LoopTake]) -> Vec<Target> {
    takes.iter().filter(|t| t.curve.is_some()).flat_map(|t| t.links.iter().cloned()).collect()
}

impl Tangents {
    /// Before a message is handled: a bound control's touch, its axes' values now.
    pub(in crate::app) fn events_control_before(&self, m: &Message) -> Option<Before> {
        if !self.events.mem.is_on(Cat::Controls) {
            return None;
        }
        let e = super::super::bind::bound_in(m).filter(|e| e.touch().is_some())?;
        let skip = |t: &Target| matches!(t.what, What::Perf { .. } | What::Chord | What::Part);
        let out: Before = e
            .axes
            .iter()
            .filter(|a| a.first().is_some_and(|t| !skip(t)))
            .filter_map(|a| self.target_travel(a.first()?).map(|v| (a.clone(), v)))
            .collect();
        (!out.is_empty()).then_some(out)
    }

    /// After it: each axis' value kept (after a pause, the value held up to it first).
    pub(in crate::app) fn events_control_after(&mut self, before: Option<Before>) {
        let Some(before) = before else { return };
        let at = self.events_beat();
        let secs = self.events_secs();
        let song = self.sec_playing().then(|| self.sec_beat());
        for (links, was) in before {
            let Some(v) = links.first().and_then(|t| self.target_travel(t)) else { continue };
            let c = &mut self.events.mem.controls;
            if c.last_at(&links).is_none_or(|l| l < at - 2.0 * HOLD) {
                c.push(&links, at - HOLD, secs, CurvePoint { v: was, song: song.map(|s| s - HOLD) });
            }
            c.push(&links, at, secs, CurvePoint { v, song });
        }
        self.events.mem.serial += 1;
        self.events_refresh();
    }

    /// A device's controller message at capture beat `at`, by its source.
    pub(in crate::app) fn events_controller(&mut self, m: &super::tap::Raw, at: f64, secs: f64, song: Option<f64>) {
        let Some(name) = self.audition.feed().ports().name(m.port).map(str::to_string) else { return };
        let mut got = Vec::new();
        crate::controls::midi_in::parse(&name, &m.bytes, &mut crate::controls::midi_in::Notes::default(), |c, v| got.push((c, v)));
        for (c, v) in got {
            if matches!(c, Control::Midi { what: MidiWhat::Cc { .. } | MidiWhat::PitchBend | MidiWhat::Pressure, .. }) {
                self.events.mem.controllers.push(&c, at, secs, CurvePoint { v: v.clamp(0.0, 1.0), song });
            }
        }
    }

    /// The targets controller `c` reaches: those of the matrix rows reading it (none: not mapped).
    fn controller_targets(&self, c: &Control) -> Vec<Target> {
        let mut out: Vec<Target> = Vec::new();
        for r in self.projects.meta.matrix.rows.iter().filter(|r| r.enabled && r.source.control().is_some_and(|s| s.takes(c))) {
            for l in &r.targets {
                if !out.contains(&l.target) {
                    out.push(l.target.clone());
                }
            }
        }
        out
    }

    /// The curves in the window, from its start: (category, quiet: not applied, points), only
    /// where they moved: a stretch at rest (two points of one value) ends a stroke, so a
    /// control left alone draws nothing.
    pub(in crate::app) fn event_curve_lines(&self, win: (f64, f64)) -> Vec<(usize, bool, Vec<(f64, f32)>)> {
        fn strokes<K>(c: &Curve<K>, win: (f64, f64)) -> Vec<Vec<(f64, f32)>> {
            // The point before the window too: a movement across its start begins at its edge.
            let before = c.ring.at_or_before(win.0).filter(|s| s.at < win.0);
            let pts: Vec<(f64, f32)> = before.into_iter().chain(c.ring.range(win.0, win.1)).map(|s| (s.at, s.v.v)).collect();
            let mut out: Vec<Vec<(f64, f32)>> = Vec::new();
            let mut open = false;
            for w in pts.windows(2) {
                let (a, b) = (w[0], w[1]);
                if (a.1 - b.1).abs() < VALUE_EPS {
                    open = false;
                    continue;
                }
                if !open {
                    let a = if a.0 < win.0 { (win.0, c.value_at(win.0).unwrap_or(a.1)) } else { a };
                    out.push(vec![(a.0 - win.0, a.1)]);
                    open = true;
                }
                if let Some(s) = out.last_mut() {
                    s.push((b.0 - win.0, b.1));
                }
            }
            out
        }
        let mut out = Vec::new();
        if self.events.mem.is_on(Cat::Controls) {
            out.extend(self.events.mem.controls.curves.iter().flat_map(|c| strokes(c, win)).map(|p| (Cat::Controls.index(), false, p)));
        }
        if self.events.mem.is_on(Cat::Controllers) {
            for c in &self.events.mem.controllers.curves {
                let quiet = self.controller_targets(&c.key).is_empty();
                out.extend(strokes(c, win).into_iter().map(|p| (Cat::Controllers.index(), quiet, p)));
            }
        }
        out
    }

    /// Where the song was at the loop's start (song beats): by what was kept in it while it
    /// played; kept stopped, its place in the bar.
    pub(in crate::app) fn events_song_at(&self, r: Region) -> f64 {
        let m = &self.events.mem;
        m.controls
            .song_at(r.from, r.to)
            .or_else(|| m.controllers.song_at(r.from, r.to))
            .or_else(|| m.notes.song_at(r, 0.0))
            .or_else(|| m.audio.song_at(r))
            .unwrap_or_else(|| r.from.rem_euclid(self.events_bar().0.max(1e-9)))
    }

    /// Curve `c`'s piece in loop `r` as a take on `links` (none: it did not change in it).
    fn curve_take<K>(&self, c: &Curve<K>, r: Region, links: Vec<Target>, song: f64) -> Option<LoopTake> {
        let first = links.first()?.clone();
        if !c.moved_in(r.from, r.to) {
            return None;
        }
        let v0 = c.value_at(r.from)?;
        let (bar, beat) = self.events_bar();
        let mut cap = Capture::new(1, [v0; 2], song, true, self.loop_beats(), bar, beat).stepped(0, self.target_steps(&first));
        for s in c.ring.range(r.from, r.to) {
            cap.push(s.at - r.from, [s.v.v; 2]);
        }
        if let Some(e) = c.value_at(r.to) {
            cap.push(r.beats(), [e; 2]);
        }
        let lp = aa::as_loop(&cap, Region { from: 0.0, to: r.beats(), unit: r.unit });
        Some(LoopTake { links, name: self.param_short(&first), curve: lp.curves.into_iter().next(), cycle: Cycle { beats: lp.beats, at: lp.at } })
    }

    /// The loop's takes of category `cat` (controls, or controllers that are mapped), and how
    /// many curves changed in it but are not mapped.
    pub(in crate::app) fn events_loop_takes(&self, r: Region, cat: Cat) -> (Vec<LoopTake>, usize) {
        if !self.events.mem.is_on(cat) {
            return (Vec::new(), 0);
        }
        let song = self.events_song_at(r);
        match cat {
            Cat::Controls => (self.events.mem.controls.curves.iter().filter_map(|c| self.curve_take(c, r, c.key.clone(), song)).collect(), 0),
            Cat::Controllers => {
                let mut unmapped = 0;
                let mut takes = Vec::new();
                for c in &self.events.mem.controllers.curves {
                    let links = self.controller_targets(&c.key);
                    if links.is_empty() {
                        unmapped += usize::from(c.moved_in(r.from, r.to));
                    } else if let Some(t) = self.curve_take(c, r, links, song) {
                        takes.push(t);
                    }
                }
                (takes, unmapped)
            }
            _ => (Vec::new(), 0),
        }
    }

    /// The menu's curves entries: the loop's curves of `cat` kept as auto-automate keeps a loop
    /// (one undo step).
    pub(in crate::app) fn events_curves_apply(&mut self, cat: Cat) {
        let Some(r) = self.events_sel() else { return };
        self.events.menu = false;
        let (takes, _) = self.events_loop_takes(r, cat);
        if takes.is_empty() {
            self.status = Some(("nothing in the loop to apply".into(), std::time::Instant::now()));
            return;
        }
        let n = takes.len();
        let on = moved(&takes);
        let what = format!("events · {} · {}", cat.word(), aa::beats_text(r.beats()));
        self.put_loop_takes(&what, takes, &[]);
        self.say_lit_curves(format!("{n} {} → automation", if n == 1 { "curve" } else { "curves" }), None, on);
        self.events_clear();
    }

    /// The loop's curves of both kinds (controls, and controllers that are mapped).
    pub(super) fn events_all_takes(&self, r: Region) -> Vec<LoopTake> {
        [Cat::Controls, Cat::Controllers].into_iter().flat_map(|c| self.events_loop_takes(r, c).0).collect()
    }

    /// The part heard as loop `r` began (in a structure, the one whose turn it was), and the
    /// beats from that part's start.
    fn events_part_place(&self, r: Region) -> Option<(u64, f64)> {
        let p = self.sections.play.as_ref()?;
        let near = p.beat - (self.events.mem.clock.last() - r.from);
        // Where the loop was in the song says it to the sample; the clock which pass it was.
        let fine = self.events_song_at(r);
        let lap = self.lap_beats().max(1e-9);
        p.part_at(fine + ((near - fine) / lap).round() * lap)
    }

    /// The part loop `r`'s curves may be tied to: the one playing, or a structure's.
    pub(super) fn events_part(&self, r: Region) -> Option<u64> {
        self.part_playing().or_else(|| self.sections.play.as_ref().filter(|p| !p.preview).and_then(|_| self.events_part_place(r)).map(|p| p.0))
    }

    /// The loop's curves applied while part `id` plays: tied to that part (its chords stay), or
    /// with the loop's chords as a new part they are tied to, or everywhere. One undo step.
    pub(in crate::app) fn events_scoped_apply(&mut self, to: super::ApplyTo) {
        use super::ApplyTo;
        let Some(r) = self.events_sel() else { return };
        self.events.menu = false;
        let mut takes = self.events_all_takes(r);
        let n = takes.len();
        let curves = format!("{n} {}", if n == 1 { "curve" } else { "curves" });
        let turned = |takes: &mut Vec<LoopTake>, at: f64| takes.iter_mut().for_each(|t| t.cycle.at = at.rem_euclid(t.cycle.beats.max(1e-9)));
        let len = aa::beats_text(r.beats());
        let on = moved(&takes);
        let (done, part) = match to {
            ApplyTo::Part => {
                let Some(id) = self.events_part(r) else { return };
                let name = self.projects.meta.sections.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default();
                let at = self.events_part_place(r).map_or(0.0, |p| p.1);
                turned(&mut takes, at);
                self.put_loop_takes(&format!("events · part {name} · {len}"), takes, &[id]);
                (format!("{curves} → part {name}"), Some(id))
            }
            ApplyTo::New => {
                let mut steps = self.events_loop_steps(r);
                if steps.is_empty() {
                    let sound = self.sections.sounding.clone().unwrap_or_else(|| self.hand_sounding());
                    steps.push(crate::model::sections::Step { at: 0.0, sound });
                }
                turned(&mut takes, 0.0);
                // One step: the matrix's edit keeps the parts as they then are too.
                let (all, id, name) = self.with_part(r.beats(), steps);
                self.projects.set_sections(all);
                self.put_loop_takes(&format!("part {name} · {len}"), takes, &[id]);
                (format!("kept as part {name} · {curves}"), Some(id))
            }
            ApplyTo::Global => {
                self.put_loop_takes(&format!("events · {len}"), takes, &[]);
                (format!("{curves} → automation"), None)
            }
        };
        self.say_lit_curves(done, part, on);
        self.events_clear();
    }

    /// The menu's choices while a part plays and the loop holds curves (none otherwise): to the
    /// part, a new part, everywhere.
    pub(super) fn events_scope_items(&self, r: Region) -> Vec<crate::ui::menu::Item> {
        use super::{ApplyTo, EventsMsg};
        use crate::ui::menu::item;
        let Some(id) = self.events_part(r) else { return Vec::new() };
        let n = self.events_all_takes(r).len();
        if n == 0 {
            return Vec::new();
        }
        let sections = &self.projects.meta.sections;
        let name = sections.iter().find(|s| s.id == id).map_or("", |s| s.name.as_str());
        let names: Vec<&str> = sections.iter().map(|s| s.name.as_str()).collect();
        let next = crate::model::sections::next_name(&names);
        let curves = if n == 1 { "1 curve".to_string() } else { format!("{n} curves") };
        let m = |to: ApplyTo| Message::Events(EventsMsg::Scoped(to));
        vec![
            item(format!("to part {name} · {curves}"), m(ApplyTo::Part), false),
            item(format!("new part {next} · chords and {curves}"), m(ApplyTo::New), false),
            item(format!("global · {curves}"), m(ApplyTo::Global), false),
        ]
    }
}
