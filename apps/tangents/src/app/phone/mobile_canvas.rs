//! The mobile canvas from the app's side (see `crate::remote::jam` for the engine that plays the
//! notes, `model::jam` for the arithmetic): the play strip (`app::margin_play`) for a phone,
//! with several fingers.
//!
//! At every tick the engine hears the song's clock and what is played on (the instrument chosen
//! on the phone, the lines of its key, the repeat), and the phones hear of the canvas (its
//! instruments, lines, choices) and of its lane: what was played while the song played, on the
//! quantisation's lines, straight on through the song's rounds, the latest [`BARS`] bars of it
//! or so.
//! The instruments are the canvas' and the piano rolls', not the drums. One choice for all
//! phones; it goes with the project.
//!
//! **Trying bars.** Bars picked in the lane stop the writing down and sound at once, looping
//! across the arrangement: the pick placed as "apply" would keep it, one undo step, as a
//! recorded take's (it is one, see `app::rec_lane`: enter keeps it here, escape throws it away,
//! another edit keeps it, undo ends it). On a canvas instrument it is shapes, on a piano roll
//! notes added to its part. A loop longer than the arrangement makes it longer (shapes) or is the
//! part's own length (notes). Another pick or quantisation places it anew. Applied or discarded,
//! the lane starts empty.

use super::super::Tangents;
use crate::model::grid::Grid;
use crate::model::jam::{self, Note, Place};
use crate::model::render::ScaleMap;
use crate::model::shapes::Shape;
use crate::remote::jam::{CHOICES, Clock, Tuning};
use crate::remote::{Jam, JamAsk, Look, Topic};
use crate::ui::{note_colour, palette, theme};
use iced::Color;
use serde_json::json;
use soundcraft_engine::model::TrackId;
use std::time::{Duration, Instant};

/// The lane's longest stretch (bars): this, or two rounds of a longer arrangement (a whole one
/// is there while the next is played), up to the most.
const BARS: i64 = 16;
const MOST_BARS: i64 = 64;
/// The lowest and highest line offered.
const PITCHES: std::ops::RangeInclusive<u8> = 24..=108;
/// How far (ticks) the song may be from where its clock ran on to before it has jumped.
const JUMP: f64 = soundcraft_time::TICKS_PER_QUARTER as f64 / 4.0;
/// How far (ticks) the phones' clock may be off before they are told, and how often they are
/// told anyway.
const DRIFT: f64 = 16.0;
const TELL: Duration = Duration::from_millis(1000);
/// The lane is sent this often at most while the song plays.
const LANE_EVERY: Duration = Duration::from_millis(50);

/// The lane's loop while it is tried (see `app::rec_lane`): its notes from its first bar on,
/// on a canvas instrument or a piano roll, and the quantisation they are on.
pub struct Loop {
    pub notes: Vec<Note>,
    pub canvas: bool,
    pub quant: Grid,
}

pub(super) struct Canvas {
    inst: Option<TrackId>,
    repeat: Option<Grid>,
    /// None: the project's grid.
    quant: Option<Grid>,
    clock: Option<Clock>,
    /// The bars tried (straight count), and the song's tick the first one starts on.
    pick: Option<(i64, i64, i64)>,
    note: Option<String>,
    /// The clock the phones have, and when they had it.
    told: Option<(Clock, Option<(i64, i64, i64)>, Instant)>,
    lane_at: Option<Instant>,
    #[cfg(test)]
    pub now: Option<Instant>,
}

impl Default for Canvas {
    fn default() -> Self {
        Canvas {
            inst: None,
            repeat: Some(Grid { den: 8, triplet: false }),
            quant: None,
            clock: None,
            pick: None,
            note: None,
            told: None,
            lane_at: None,
            #[cfg(test)]
            now: None,
        }
    }
}

impl Canvas {
    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(n) = self.now {
            return n;
        }
        Instant::now()
    }
}

/// An instrument offered: its track, its place on the canvas (none: a piano roll's), its colour.
struct Offered {
    track: TrackId,
    inst: Option<usize>,
    color: Color,
}

fn css(c: Color) -> String {
    let b = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("rgba({},{},{},{:.3})", b(c.r), b(c.g), b(c.b), c.a)
}

/// The app's colours for the phones' page.
pub(super) fn look() -> Look {
    let vars = [
        ("bg", theme::background()),
        ("text", theme::text()),
        ("dim", theme::text_dim()),
        ("faint", theme::text_faint()),
        ("line", theme::line()),
        ("line2", theme::line_strong()),
        ("edge", theme::ink(150)),
        ("s1", theme::surface()),
        ("s2", theme::surface_2()),
        ("s3", theme::surface_3()),
        ("card", theme::secondary_ground()),
        ("pop", theme::popover_fill()),
        ("field", note_colour::ground()),
        ("rail", theme::ink(30)),
        ("accent", theme::accent()),
        ("accent2", theme::fade(theme::accent(), 0.7)),
        ("wash", theme::accent_wash(0.28)),
        ("sig", theme::SIGNATURE),
        ("rec", theme::rec_lamp()),
        ("recring", theme::rec()),
        ("err", theme::error()),
    ];
    Look { dark: theme::is_dark(), ground: palette::hex(theme::background()), vars: vars.into_iter().map(|(k, c)| (k, css(c))).collect() }
}

/// The bars the notes are in, from … to, `most` at most (the latest).
fn window(notes: &[Note], bar: i64, most: i64) -> Option<(i64, i64)> {
    let last = notes.iter().map(|n| n.from).max()?.div_euclid(bar) + 1;
    let first = notes.iter().map(|n| n.from).min()?.div_euclid(bar).max(last - most);
    Some((first * bar, last * bar))
}

impl Tangents {
    /// The mobile canvas and its phones meet (see the module notes).
    pub(super) fn phone_canvas_tick(&mut self) {
        let Some(s) = &self.phone.server else { return };
        s.set_look(look());
        let (engine, asks) = (std::sync::Arc::clone(s.jam()), s.take_jam());
        self.canvas_clock(&engine);
        self.canvas_tune(&engine);
        // Tried no more (kept, undone or left in the app): the lane starts anew.
        if self.phone.canvas.pick.is_some() && !self.trying() {
            self.canvas_over(&engine);
        }
        for a in asks {
            self.canvas_ask(&engine, a);
            self.sync();
        }
        self.canvas_tune(&engine);
        self.canvas_tell(&engine);
    }

    /// Another project: the choices and what was played go with the one left.
    pub(in crate::app) fn phone_canvas_forget(&mut self) {
        if let Some(s) = &self.phone.server {
            s.jam().release_all();
            s.jam().open_log(true);
            s.jam().clear_log();
        }
        self.phone.canvas = Canvas::default();
    }

    /// The link stops or starts anew: a loop tried from it is thrown away.
    pub(super) fn phone_canvas_drop(&mut self) {
        if self.trying() {
            self.rec_lane_discard();
            self.sync();
        }
        let c = &mut self.phone.canvas;
        (c.pick, c.clock, c.told, c.lane_at, c.note) = (None, None, None, None, None);
    }

    /// The bars the lane keeps.
    fn lane_bars(&self) -> i64 {
        (2 * self.studio.bars()).clamp(BARS, MOST_BARS)
    }

    /// Whether a loop from the phone is being tried.
    fn trying(&self) -> bool {
        self.rec.lane.as_ref().is_some_and(|l| l.phone_loop.is_some())
    }

    fn canvas_over(&mut self, engine: &Jam) {
        self.phone.canvas.pick = None;
        engine.open_log(true);
        engine.clear_log();
    }

    /// The song's clock for the engine, straight on from the last while the song neither jumped
    /// nor stopped.
    fn canvas_clock(&mut self, engine: &Jam) {
        let now = self.phone.canvas.now();
        let song = self.head_ticks() as f64;
        let rate = self.studio.bpm().max(1.0) / 60.0 * soundcraft_time::TICKS_PER_QUARTER as f64;
        let (a, b) = self.studio.lap_ticks();
        let lap = (self.studio.looping && b > a && song < b as f64).then_some((a as f64, b as f64));
        let playing = self.playing();
        let ahead = self.heard_head().map_or(0, |(heard, _)| (self.player.free_position() - heard).max(0));
        let lead = ahead as f64 / self.samples_per_beat().max(1.0) * soundcraft_time::TICKS_PER_QUARTER as f64;
        let last = self.phone.canvas.clock;
        let fresh = |epoch| Clock { playing, at: now, song, straight: song, lap, bar: self.studio.ticks_per_bar().max(1), rate, lead, epoch };
        let k = match last {
            None => fresh(engine.clock().epoch + 1),
            Some(l) if l.playing != playing => fresh(l.epoch + 1),
            // Stopped, the count just runs (repeats are counted from the press).
            Some(l) if !playing => Clock { straight: l.straight_at(now), epoch: l.epoch, ..fresh(0) },
            Some(l) => {
                let ran = l.straight_at(now);
                let mut off = song - l.song_at(ran);
                if let Some((a, b)) = l.lap {
                    off -= ((off / (b - a)).round()) * (b - a);
                }
                if off.abs() > JUMP {
                    fresh(l.epoch + 1)
                } else {
                    // A whole number of ticks between the two counts: the song's lines are the
                    // straight count's.
                    let shift = (ran + off - song).round();
                    Clock { straight: song + shift, lead: l.lead + (lead - l.lead) * 0.1, epoch: l.epoch, ..fresh(0) }
                }
            }
        };
        self.phone.canvas.clock = Some(k);
        engine.set_clock(k);
    }

    /// The instruments a phone may play: the canvas', then the piano rolls (not the drums).
    fn canvas_offered(&self) -> Vec<Offered> {
        let shapes =
            self.studio.instruments().into_iter().enumerate().map(|(i, x)| Offered { track: x.track, inst: Some(i), color: self.inst_color(i) });
        let rolls = self.studio.roll_tracks().into_iter().map(|x| Offered { track: x.track, inst: None, color: self.roll_color(x.track) });
        shapes.chain(rolls).filter(|o| !self.studio.is_drum_track(o.track)).collect()
    }

    /// The instrument played: the one chosen, else the one edited in the app, else the first.
    fn canvas_track(&self) -> Option<Offered> {
        let mut all = self.canvas_offered();
        let place = |t: Option<TrackId>| all.iter().position(|o| Some(o.track) == t);
        let i = place(self.phone.canvas.inst).or_else(|| place(Some(self.studio.synth))).unwrap_or(0);
        (i < all.len()).then(|| all.swap_remove(i))
    }

    fn canvas_scale(&self, t: TrackId) -> ScaleMap {
        let e = self.effective(t);
        ScaleMap::new(e.root, &e.mode)
    }

    fn canvas_quant(&self, t: TrackId) -> Grid {
        self.phone.canvas.quant.unwrap_or_else(|| self.grid_of(t))
    }

    /// The engine hears what is played on.
    fn canvas_tune(&mut self, engine: &Jam) {
        let chosen = self.canvas_track();
        // It stays chosen from here on (another one edited in the app does not change it).
        self.phone.canvas.inst = chosen.as_ref().map(|o| o.track);
        let pitches = chosen.as_ref().map_or_else(Vec::new, |o| {
            let scale = self.canvas_scale(o.track);
            PITCHES.filter(|p| scale.degree_of(*p).is_some()).collect()
        });
        let filter = chosen.as_ref().is_some_and(|o| self.canvas_filter(o.track));
        let inst = chosen.map(|o| (o.track.0, self.studio.audition_channel(o.track)));
        engine.tune(Tuning { inst, pitches, repeat: self.phone.canvas.repeat, filter });
    }

    /// Whether `t` plays a built-in instrument with a filter the canvas can reach.
    fn canvas_filter(&self, t: TrackId) -> bool {
        use crate::app::inst_switch::Pos;
        matches!(self.inst_pos(t), Pos::Synth | Pos::Mid | Pos::Piano)
    }

    fn canvas_ask(&mut self, engine: &Jam, a: JamAsk) {
        self.phone.canvas.note = None;
        match a {
            JamAsk::Inst(id) => {
                if self.trying() {
                    self.phone.canvas.note = Some("apply or discard the loop first".into());
                } else if self.canvas_offered().iter().any(|o| o.track.0 == id) {
                    self.phone.canvas.inst = Some(TrackId(id));
                }
            }
            JamAsk::Repeat(g) => self.phone.canvas.repeat = g,
            JamAsk::Quantise(g) => {
                self.phone.canvas.quant = g;
                if let Some((a, b, _)) = self.phone.canvas.pick {
                    self.canvas_pick(engine, a, b);
                }
            }
            JamAsk::Pick(a, b) => self.canvas_pick(engine, a, b),
            JamAsk::Keep if self.trying() => {
                self.rec_lane_keep();
                if !self.trying() {
                    self.canvas_over(engine);
                }
            }
            JamAsk::Discard if self.trying() => {
                self.rec_lane_discard();
                self.canvas_over(engine);
            }
            // Nothing tried: discard empties the lane.
            JamAsk::Discard => engine.clear_log(),
            JamAsk::Keep => {}
            JamAsk::Prefs(changes) => self.phone_prefs(&changes),
        }
    }

    /// Bars `a` … `b` (straight count) of what was played, heard looping (see the module notes).
    fn canvas_pick(&mut self, engine: &Jam, a: i64, b: i64) {
        let Some(on) = self.canvas_track() else { return };
        let (bar, quant) = (self.studio.ticks_per_bar().max(1), self.canvas_quant(on.track));
        let trying = self.trying();
        if !trying && (self.rec.lane.is_some() || self.rec.take.is_some() || self.roll_rec.take.is_some() || self.sections.take.is_some()) {
            self.phone.canvas.note = Some("a take is open in tangents: keep it or throw it away first".into());
            return;
        }
        let log = engine.log();
        let notes = jam::quantised(&log.notes, quant, bar, log.now);
        let Some((from, to)) = window(&notes, bar, self.lane_bars()) else { return };
        let a = (a.div_euclid(bar) * bar).clamp(from, to - bar);
        let b = (b.saturating_add(bar - 1).div_euclid(bar) * bar).clamp(a + bar, to);
        let notes: Vec<Note> =
            notes.iter().filter(|n| n.from >= a && n.from < b).map(|n| Note { from: n.from - a, to: n.to.min(b) - a, ..*n }).collect();
        if notes.is_empty() {
            self.phone.canvas.note = Some("nothing played in those bars".into());
            return;
        }
        engine.open_log(false);
        let song = (log.began.song_at(a as f64).round() as i64).rem_euclid(self.studio.total_ticks().max(1));
        self.phone.canvas.pick = Some((a, b, song));
        let taken = Loop { notes, canvas: on.inst.is_some(), quant };
        self.rec_lane_try(on.track, taken, song, b - a);
        if !self.rec_lane_tried() {
            // It could not be placed (the status says why).
            self.phone.canvas.note = self.status.as_ref().map(|s| s.0.clone());
            self.rec_lane_discard();
            self.canvas_over(engine);
            return;
        }
        if !trying {
            self.status = Some(("a loop from the phone: enter keeps it, esc throws it away".into(), Instant::now()));
            // Heard at once, the song stopped or not.
            if !self.playing() {
                self.toggle_play();
            }
        }
    }

    /// The loop tried on canvas instrument `t`, from song tick `from`, `len` ticks long, as
    /// shapes across the arrangement: one undo step. The rounds are linked copies. An arrangement
    /// shorter than the loop grows first, what is there played over again (as ×2 does).
    pub(in crate::app) fn place_phone_loop(&mut self, t: TrackId, taken: &Loop, from: i64, len: i64) -> Result<(), String> {
        let inst = self.studio.instruments().iter().position(|i| i.track == t).ok_or("the instrument is gone")?;
        let key = self.studio.gesture("phone");
        let r = self.place_phone_loop_in(&key, inst, t, taken, from, len);
        self.studio.end_gesture();
        self.autorepeat_seen();
        super::super::keep_the_beat(&self.player, &self.studio);
        r
    }

    fn place_phone_loop_in(&mut self, key: &str, inst: usize, t: TrackId, taken: &Loop, from: i64, len: i64) -> Result<(), String> {
        let (bar, bars) = (self.studio.ticks_per_bar().max(1), self.studio.bars().max(1));
        if len > bars * bar {
            // The next whole number of times the arrangement that the loop fits in.
            let need = (len + bar - 1) / bar;
            self.grow_in(key, (need + bars - 1) / bars * bars)?;
        }
        let scale = self.canvas_scale(t);
        let grids = [self.grid_of(t), taken.quant];
        let place = Place { inst, scale: &scale, from, len, total: self.studio.total_ticks(), bar, grids };
        let tiles = jam::loop_shapes(&taken.notes, &place, |s, steps| self.shapes_from_notes(s, &scale, steps));
        let mut all = self.canvas.shapes.clone();
        let mut starts: Vec<usize> = Vec::new();
        for tile in tiles {
            let at = all.len();
            let group = if tile.shapes.len() > 1 { vec![crate::model::group::next_id(&all)] } else { Vec::new() };
            all.extend(tile.shapes.into_iter().map(|s| Shape { group: group.clone(), ..s }));
            if let Some(of) = tile.copy_of.and_then(|i| starts.get(i)).copied() {
                (0..all.len() - at).for_each(|k| crate::model::link::join(&mut all, of + k, at + k));
            }
            starts.push(at);
        }
        let mark = self.new_mark();
        self.commit(key, mark, all)
    }

    /// The phones hear of the canvas, its lane and the clock.
    fn canvas_tell(&mut self, engine: &Jam) {
        let Some(on) = self.canvas_track() else {
            if let Some(s) = &self.phone.server {
                s.tell(Topic::Canvas, json!({"t": "canvas", "insts": [], "lines": []}).to_string());
            }
            return;
        };
        let canvas = self.canvas_message(&on);
        let bar = self.studio.ticks_per_bar().max(1);
        let log = engine.log();
        let trying = self.trying();
        let lane = {
            let notes = jam::quantised(&log.notes, self.canvas_quant(on.track), bar, log.now);
            if let Some((from, _)) = window(&notes, bar, self.lane_bars()).filter(|_| !trying) {
                engine.trim(from as f64 - bar as f64);
            }
            self.canvas_lane(&notes, &log.began, bar, log.live)
        };
        let now = self.phone.canvas.now();
        let k = self.phone.canvas.clock.unwrap_or_default();
        let pick = self.phone.canvas.pick.filter(|_| trying);
        let due = self.phone.canvas.told.as_ref().is_none_or(|(t, p, at)| {
            t.epoch != k.epoch
                || t.rate.to_bits() != k.rate.to_bits()
                || *p != pick
                || (k.playing && (now.saturating_duration_since(*at) >= TELL || (t.straight_at(k.at) - k.straight).abs() > DRIFT))
        });
        let lane_due = !k.playing || self.phone.canvas.lane_at.is_none_or(|t| now.saturating_duration_since(t) >= LANE_EVERY);
        let Some(s) = &self.phone.server else { return };
        s.tell(Topic::Canvas, canvas);
        if lane_due {
            s.tell(Topic::Lane, lane);
            self.phone.canvas.lane_at = Some(now);
        }
        if due {
            // The loop tried goes round its own bars.
            let (at, round) = match pick {
                Some((a, b, song)) => (a as f64 + (k.song - song as f64).rem_euclid((b - a) as f64), Some([a, b])),
                None => (k.straight, None),
            };
            s.tell(Topic::Clock, json!({"t": "clock", "playing": k.playing, "at": at, "rate": k.rate, "round": round}).to_string());
            self.phone.canvas.told = Some((k, pick, now));
        }
    }

    fn canvas_message(&self, on: &Offered) -> String {
        let insts: Vec<_> = self
            .canvas_offered()
            .iter()
            .map(|o| {
                let name = self.studio.engine.session().track(o.track).map_or_else(String::new, |x| x.name.to_lowercase());
                json!([o.track.0, name.chars().take(40).collect::<String>(), palette::hex(theme::track_ink(o.color))])
            })
            .collect();
        let scale = self.canvas_scale(on.track);
        let lines: Vec<_> = PITCHES
            .filter_map(|p| {
                let (root, _) = scale.rank(scale.degree_of(p)?);
                Some(json!([p, crate::model::scales::pitch_name(p).to_lowercase(), palette::hex(note_colour::of(i32::from(p))), root]))
            })
            .collect();
        let project = self.grid_of(on.track);
        json!({
            "t": "canvas",
            "insts": insts,
            "inst": on.track.0,
            "lines": lines,
            "choices": CHOICES.map(Grid::label),
            "repeat": self.phone.canvas.repeat.map(Grid::label),
            "quant": self.canvas_quant(on.track).label(),
            "project": project.label(),
            "filter": self.canvas_filter(on.track),
            "trying": self.trying(),
            "note": self.phone.canvas.note,
        })
        .to_string()
    }

    /// The lane: `notes`, on the straight count `began` starts, its bars numbered as the song's.
    fn canvas_lane(&self, notes: &[Note], began: &Clock, bar: i64, live: bool) -> String {
        let Some((from, to)) = window(notes, bar, self.lane_bars()) else { return json!({"t": "lane", "bars": 0}).to_string() };
        let nums: Vec<i64> = (from / bar..to / bar).map(|k| began.song_at((k * bar) as f64).round() as i64 / bar + 1).collect();
        let shown: Vec<_> = notes.iter().filter(|n| n.from >= from).map(|n| json!([n.pitch, n.from - from, n.to - from])).collect();
        let pick = self.phone.canvas.pick.filter(|_| self.trying()).map(|(a, b, _)| [a, b]);
        json!({
            "t": "lane", "bar": bar, "beat": self.studio.ticks_per_beat(), "from": from, "bars": (to - from) / bar,
            "run": self.studio.bars(), "nums": nums, "notes": shown, "pick": pick, "live": live,
        })
        .to_string()
    }
}

#[cfg(test)]
#[path = "mobile_canvas_tests.rs"]
mod tests;
