//! The global loop switch and the loop region.
//!
//! The toolbar's loop button (cmd l), next to "to the start": on (the default), the arrangement
//! goes round; off, it plays to its end and stops there (the playhead stays at the end, as a stop
//! leaves it where it was; the next play begins at the start).
//!
//! A drag in the timeline header (the canvas' or the piano roll's) sets a region: on the grid,
//! freely with alt or snap off. Its handles resize it, the bar between them (the header's lower
//! half) moves it, a double-click on it clears it; a click sets the playhead as ever (when it is
//! let go, so a drag does not move it). Playback goes round the region instead of the
//! arrangement, or (loop off) ends at its end. Started past the region's end, it starts at the
//! region's start; started before it, it plays into it. The player hears of a changed region
//! when the drag is let go, and goes on without a seek.
//!
//! Both are transport state, saved in the tangents file like the tracks' play/stop: not undo
//! steps, not modulation targets; a bounce or an export never looks at them. While a take
//! records they hold still, as "to the start" does: the take counts the loop it began in.

use super::Tangents;
use crate::model::notes::{DRAG_THRESHOLD, RULER_H};
use crate::model::region::{self, Grab};
use crate::studio::Studio;
use iced::Point;
use soundcraft_playback::{Bounds, Player};
use soundcraft_time::Range;
use std::time::{Duration, Instant};

const DOUBLE_CLICK: Duration = Duration::from_millis(350);
/// The shortest region with snap off: a sixteenth of a beat.
const LEAST: i64 = soundcraft_time::TICKS_PER_QUARTER / 16;

/// A press in the timeline header, held.
#[derive(Clone, Copy, Debug)]
pub struct HeaderDrag {
    grab: Grab,
    from: f32,
    moved: bool,
    /// The region at the press.
    was: Option<(i64, i64)>,
}

/// The header's press and the click before it (for a double-click).
#[derive(Default)]
pub struct HeaderState {
    drag: Option<HeaderDrag>,
    clicked: Option<(Instant, f32)>,
}

impl Studio {
    /// The loop region within the arrangement as it is now (ticks).
    pub fn region_now(&self) -> Option<(i64, i64)> {
        self.region.and_then(|r| region::within(r, self.total_ticks()))
    }

    /// What playback goes round or ends after (ticks): the region, else the arrangement.
    pub fn lap_ticks(&self) -> (i64, i64) {
        self.region_now().unwrap_or((0, self.total_ticks()))
    }

    /// [`Studio::lap_ticks`] in samples.
    pub fn lap_range(&self) -> (i64, i64) {
        let (a, b) = self.lap_ticks();
        (self.samples_at(a), self.samples_at(b))
    }

    /// The samples the player takes from sample `pos` of the timeline to `beats` further on in the
    /// song, going round `lap` (ticks). Exact where a note is struck: it ends on a tick, whose
    /// sample is the timeline's own, and each time round is as many whole samples as the player's.
    /// (Beats times the samples a beat are neither: some samples late, a change on a bar line
    /// misses the note struck on it.)
    pub fn samples_on(&self, lap: (i64, i64), pos: i64, beats: f64) -> i64 {
        let at = self.ticks_at(pos);
        let tick = at + (beats * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64;
        let (a, b) = lap;
        let len = (b - a).max(1);
        // (Past the lap already: it goes straight on.)
        let laps = if tick >= b && at <= b { (tick - a).div_euclid(len) } else { 0 };
        let round = self.samples_at(b) - self.samples_at(a);
        (laps * round + self.samples_at(tick - laps * len) - pos).max(0)
    }

    /// The region the transport goes round, samples (none: the arrangement, or the loop is off).
    pub fn looped_region(&self) -> Option<(i64, i64)> {
        (self.looping && self.region_now().is_some()).then(|| self.lap_range())
    }

    /// Where the player goes round or ends.
    pub(crate) fn bounds(&self) -> Bounds {
        let whole = self.loop_range().1;
        // A piano roll take's own window comes first (see `loop_hold`).
        if let Some((a, b)) = self.loop_hold {
            return Bounds { range: Range::new(a, b), looped: true, region: false, whole };
        }
        let (a, b) = self.lap_range();
        Bounds { range: Range::new(a, b), looped: self.looping, region: self.region_now().is_some(), whole }
    }
}

/// Plays `studio`'s arrangement on `player` from `from`: round its loop or to its end, as its
/// switch and region say.
pub(crate) fn play_from(player: &Player, studio: &Studio, from: i64) {
    let b = studio.bounds();
    player.play(from, (!b.looped).then_some(b.range.end), b.looped.then_some(b.range));
    player.set_bounds(b);
}

impl Tangents {
    /// Where play starts with the playhead at `pos`: there, unless what plays ends before it.
    pub(super) fn start_at(&self, pos: i64) -> i64 {
        let (a, b) = self.studio.lap_range();
        if (0..b).contains(&pos) { pos } else { a }
    }

    /// The loop's length as it goes round, beats (see [`Tangents::loop_beats`]: the
    /// arrangement's).
    pub(super) fn lap_beats(&self) -> f64 {
        let (a, b) = self.lap();
        (b - a) as f64 / soundcraft_time::TICKS_PER_QUARTER as f64
    }

    /// What the song goes round (ticks): the loop, or the arrangement with the loop off.
    fn lap(&self) -> (i64, i64) {
        if self.studio.looping { self.studio.lap_ticks() } else { (0, self.studio.total_ticks()) }
    }

    /// The free-clock sample `beats` on from the moment `clocks` were read (see
    /// [`Tangents::sec_clocks`], [`Studio::samples_on`]).
    pub(super) fn free_in(&self, (free, pos): (i64, i64), beats: f64) -> i64 {
        free + self.studio.samples_on(self.lap(), pos, beats)
    }

    /// The free clock's `at` on the clock that counts the arrangement's passes (see
    /// `Player::lap_position`).
    pub(super) fn lap_clock(&self, at: i64) -> i64 {
        at - self.player.region_back()
    }

    /// The loop switch.
    pub(super) fn toggle_loop(&mut self) {
        if self.can_jump() {
            self.studio.looping = !self.studio.looping;
            self.loop_changed();
        }
    }

    /// The switch or the region changed: saved, and the player told.
    fn loop_changed(&mut self) {
        self.projects.note_loop(&self.studio);
        if self.player.is_playing() {
            self.player.set_bounds(self.studio.bounds());
        }
    }

    /// A press at `at` in the timeline header.
    pub(super) fn header_press(&mut self, at: Point) {
        let now = Instant::now();
        let vp = self.view.vp;
        let shown = self.studio.region_now();
        let on = shown.map(|(a, b)| (vp.x_of(a), vp.x_of(b)));
        let head = Some(vp.x_of(self.head_ticks()));
        // A take counts its bars on the loop it began in: the header only seeks meanwhile.
        let grab = if self.can_jump() { region::grab(at.x, at.y >= RULER_H / 2.0, on, head, crate::ui::canvas::HEAD_HIT) } else { Grab::Head };
        let double = self.header.clicked.take().is_some_and(|(t, x)| now.duration_since(t) <= DOUBLE_CLICK && (x - at.x).abs() <= 6.0);
        let over = on.is_some_and(|(a, b)| at.x >= a - region::HANDLE_HIT && at.x <= b + region::HANDLE_HIT);
        if double && over && self.can_jump() {
            self.studio.region = None;
            self.loop_changed();
            self.header.drag = None;
            return;
        }
        self.header.clicked = Some((now, at.x));
        self.header.drag = Some(HeaderDrag { grab, from: at.x, moved: false, was: shown });
        if grab == Grab::Head {
            self.seek(at.x);
        }
    }

    /// The pointer at `x` with the header held; `free`: off the grid.
    pub(super) fn header_drag(&mut self, x: f32, free: bool) {
        let Some(d) = &mut self.header.drag else { return };
        if d.grab == Grab::Head {
            self.seek(x);
            return;
        }
        d.moved |= (x - d.from).abs() >= DRAG_THRESHOLD;
        if !d.moved {
            return;
        }
        let d = *d;
        self.header.clicked = None;
        let (vp, total, steps) = (self.view.vp, self.studio.total_ticks(), self.steps());
        let free = free || !self.view.snap;
        let least = if free { LEAST } else { steps.len(0).max(LEAST) };
        let snap = |t: f64| if free { t.round() as i64 } else { steps.snap(t.round() as i64) };
        self.studio.region = region::dragged(d.grab, d.was, (vp.ticks_at(d.from), vp.ticks_at(x)), total, least, snap);
    }

    /// The header let go: a click sets the playhead, a drag's region is kept and played.
    pub(super) fn header_release(&mut self) {
        match self.header.drag.take() {
            Some(HeaderDrag { grab: Grab::Head, .. }) | None => {}
            Some(d) if d.moved => self.loop_changed(),
            Some(d) => self.seek(d.from),
        }
    }
}

#[cfg(test)]
mod tests;
