//! Room for the tracks under the canvas, made rather than scrolled for.
//!
//! When the tracks would no longer fit under the editor (one added, opened or dragged taller,
//! the window smaller), the app makes room, in this order:
//!
//! 1. the canvas gives way, down to [`CANVAS_MIN_H`]; its vertical factor follows so the pitch
//!    range it showed still shows, just smaller ([`Tangents::keep_canvas_range`], on every
//!    change of the canvas' height);
//! 2. automation strips open by themselves shut (see `auto_strip`), then other tracks fold, the least recently touched first (touched: added, opened, resized or
//!    alt-clicked, see [`Tangents::lane_notice`]); never the
//!    one touched last, nor the one being dragged (and while a header is dragged only the
//!    tracks above it, so its bottom stays where it is);
//! 3. only then, with everything else folded and the canvas at its least, the area scrolls.
//!
//! Nothing opens again by itself when room frees up. All of it is view state, never an undo
//! step: folds are where a fold by hand is, the canvas' factor is kept with the zoom.
//!
//! An alt-click on a track's fold handle opens that track and folds every other one
//! ([`Tangents::solo_lane`]).

use super::Tangents;
use super::heights::Kind;
use crate::model::notes::RULER_H;
use soundcraft_engine::model::TrackId;

/// The least a drum row, and a piano roll track's editor, give way to for an automation strip.
const SQUEEZED_ROW_H: f32 = 9.0;
const SQUEEZED_ROLL_H: f32 = 96.0;

/// The least height the canvas gives way to (its ruler included).
pub const CANVAS_MIN_H: f32 = 144.0;
/// Points the tracks may be over their room before anything happens (rounding).
pub const SLACK: f32 = 0.5;

/// What the fitting remembers between looks.
#[derive(Debug, Default)]
pub struct LaneFit {
    /// Tracks by when they were last touched, least recent first.
    touched: Vec<u64>,
    /// Each track at the last look and whether it was folded by hand.
    seen: Vec<(u64, bool)>,
    /// The canvas' height when last laid out (see [`Tangents::keep_canvas_range`]).
    pub canvas_h: f32,
}

impl Tangents {
    /// Whether track `t` is folded by hand (the key panel's hold not counted).
    fn folded_by_hand(&self, t: u64, kind: Kind) -> bool {
        match kind {
            Kind::Drums => self.view.folded_drums.contains(&t),
            Kind::Audio => self.view.folded_audio.contains(&t),
            Kind::Roll => self.rolls_ui.folded.contains(&t),
        }
    }

    /// Whether track `t` shows folded.
    fn shows_folded(&self, t: u64, kind: Kind) -> bool {
        match kind {
            Kind::Drums => self.drum_folded(t),
            Kind::Audio => self.audio_folded(t),
            Kind::Roll => self.rolls_ui.folded.contains(&t),
        }
    }

    /// Track `t` shown folded (or open), as a click on its handle would.
    fn fold_lane(&mut self, t: TrackId, fold: bool) {
        let Some(kind) = self.lane_kind(t) else { return };
        if self.shows_folded(t.0, kind) == fold {
            return;
        }
        match kind {
            Kind::Drums => self.toggle_fold(false, t.0),
            Kind::Audio => self.toggle_fold(true, t.0),
            Kind::Roll if fold => self.rolls_ui.folded.push(t.0),
            Kind::Roll => self.rolls_ui.folded.retain(|x| *x != t.0),
        }
    }

    /// Track `t` is used now: open, the last to fold.
    pub(super) fn lane_use(&mut self, t: TrackId) {
        self.fold_lane(t, false);
        self.touch(t.0);
    }

    fn touch(&mut self, t: u64) {
        self.lane_fit.touched.retain(|x| *x != t);
        self.lane_fit.touched.push(t);
    }

    /// Notes what was touched since the last look: tracks new or opened by hand, the track
    /// being resized. (The edited drum track is no sign: it moves from track to track within a
    /// message.)
    pub(super) fn lane_notice(&mut self) {
        let lanes = self.lane_tracks();
        let mut seen = Vec::with_capacity(lanes.len());
        for t in &lanes {
            let Some(kind) = self.lane_kind(*t) else { continue };
            let folded = self.folded_by_hand(t.0, kind);
            let before = self.lane_fit.seen.iter().find(|s| s.0 == t.0).map(|s| s.1);
            if before.is_none_or(|was| was && !folded) {
                self.touch(t.0);
            }
            seen.push((t.0, folded));
        }
        self.lane_fit.seen = seen;
        if let Some(r) = self.view.resizing {
            self.touch(r.track);
        }
        self.lane_fit.touched.retain(|t| lanes.iter().any(|x| x.0 == *t));
    }

    /// The tracks' height under the editor, headers and helpers and all, as laid out.
    pub(super) fn lanes_natural_h(&self) -> f32 {
        let lanes = self.lane_tracks();
        let audio = self.rec.open.filter(|t| lanes.contains(t)).map_or(0.0, |_| super::audio_view::HELPER_H);
        let roll = self.roll_rec.open.filter(|t| lanes.contains(t)).map_or(0.0, |t| self.roll_helper_h(t));
        self.lanes_h() + audio + roll
    }

    /// Folds tracks, the least recently touched first, until the tracks fit under the canvas at
    /// its least (see the module's doc); returns the height the tracks above the one being
    /// dragged gave (all of them, outside a drag).
    pub(super) fn fit_lanes(&mut self) -> f32 {
        let h = self.editors_h.get();
        if h <= 0.0 {
            return 0.0;
        }
        if self.view.resizing.is_none() {
            self.autos.grid_gives.clear();
            self.autos.strip_gives.clear();
        }
        let gave = self.fold_for_room(h);
        if self.view.resizing.is_none() {
            self.squeeze_for_strips(h);
        }
        gave
    }

    /// Still no room with everything else folded and an automation strip open: the grids of the
    /// tracks left open give of their height, then the strips of theirs, so the curves are in
    /// view. As shown only; their own heights come back with the room.
    fn squeeze_for_strips(&mut self, h: f32) {
        use super::auto_strip::{BODY_MIN, CANVAS, HEAD_H};
        let over = |a: &Self| a.lanes_natural_h() - a.lanes_room(h);
        let lanes: Vec<TrackId> = self.lane_tracks().into_iter().filter(|t| self.lane_kind(*t).is_some_and(|k| !self.shows_folded(t.0, k))).collect();
        let open: Vec<u64> = lanes.iter().map(|t| t.0).chain([CANVAS]).filter(|k| self.autos_open(*k)).collect();
        if open.is_empty() {
            return;
        }
        self.squeeze_grids(h, &lanes, SQUEEZED_ROW_H);
        for key in open {
            let o = over(self);
            if o > SLACK {
                self.autos.strip_gives.insert(key, o.min(self.auto_strip_h(key) - HEAD_H - BODY_MIN).max(0.0));
            }
        }
        // (The last of it: drum rows at their very least.)
        self.squeeze_grids(h, &lanes, super::heights::DRUM_ROW_MIN);
    }

    /// The grids of `lanes` give what is wanting, a drum row down to `row_h`.
    fn squeeze_grids(&mut self, h: f32, lanes: &[TrackId], row_h: f32) {
        for &t in lanes {
            let o = self.lanes_natural_h() - self.lanes_room(h);
            let body = self.track_h(t);
            let least = match self.lane_kind(t) {
                Some(Kind::Drums) => self.drum_rows(t).len() as f32 * row_h + self.link_strip_h(t),
                Some(Kind::Roll) => SQUEEZED_ROLL_H,
                Some(Kind::Audio) => super::heights::AUDIO_MIN,
                _ => body,
            };
            if o > SLACK && body > least {
                *self.autos.grid_gives.entry(t.0).or_default() += o.min(body - least);
            }
        }
    }

    /// The folding of [`Self::fit_lanes`], the editors' column `h` tall.
    fn fold_for_room(&mut self, h: f32) -> f32 {
        let mut room = self.lanes_room(h);
        let mut need = self.lanes_natural_h();
        if need <= room + SLACK {
            return 0.0;
        }
        let lanes = self.lane_tracks();
        // The automation strips nobody opened by hand shut first.
        for key in lanes.iter().map(|t| t.0).chain([super::auto_strip::CANVAS]) {
            if need > room + SLACK && self.view.resizing.is_none() && self.shut_autos(key) > 0.0 {
                (room, need) = (self.lanes_room(h), self.lanes_natural_h());
            }
        }
        let drag = self.view.resizing.map(|r| r.track);
        let keep = drag.or_else(|| self.lane_fit.touched.last().copied());
        let upto = drag.and_then(|d| lanes.iter().position(|t| t.0 == d)).unwrap_or(lanes.len());
        let rank = |t: u64| self.lane_fit.touched.iter().position(|x| *x == t).map_or(-1, |i| i as i64);
        let mut order: Vec<(i64, usize, TrackId)> = lanes
            .iter()
            .take(upto)
            .enumerate()
            .filter(|(_, t)| Some(t.0) != keep && self.lane_kind(**t).is_some_and(|k| !self.shows_folded(t.0, k)))
            .map(|(i, t)| (rank(t.0), i, *t))
            .collect();
        order.sort_unstable();
        let mut gave = 0.0;
        for (_, _, t) in order {
            if need <= room + SLACK {
                break;
            }
            let before = self.lane_h(t);
            self.fold_lane(t, true);
            let d = before - self.lane_h(t);
            need -= d;
            gave += d;
        }
        // Folded by the app, not touched: noted as seen.
        self.lane_notice();
        gave
    }

    /// After every message: what was touched noted, then room made.
    pub(super) fn lane_fit_follow(&mut self) {
        self.lane_notice();
        let _ = self.fit_lanes();
    }

    /// The main window's height now `h`: the editors' column grows or shrinks alike (until it
    /// is laid out again), and room is made.
    pub(super) fn lane_fit_window(&mut self, old: f32, h: f32) {
        let e = self.editors_h.get();
        if old > 0.0 && e > 0.0 {
            self.editors_h.set((e + h - old).max(0.0));
        }
        self.lane_fit_follow();
    }

    /// Track `t` open, every other one folded (an alt-click on its handle).
    pub(super) fn solo_lane(&mut self, t: TrackId) {
        for x in self.lane_tracks() {
            self.fold_lane(x, x != t);
        }
        self.lane_notice();
        self.touch(t.0);
    }

    /// The canvas' top and bottom degrees as it shows `h` tall.
    pub(super) fn canvas_span(&self, h: f32) -> (f64, f64) {
        let cv = self.canvas_view();
        (cv.d_at(RULER_H), cv.d_at(h))
    }

    /// The canvas now `h` tall shows the degrees `top..bottom` it showed: its own factor and
    /// its scroll follow (within their limits). Kept with the zoom; not an undo step.
    pub(super) fn keep_canvas_range(&mut self, (top, bottom): (f64, f64), h: f32) {
        let span = (top - bottom) as f32;
        if span <= 0.0 || h <= RULER_H {
            return;
        }
        let want = (h - RULER_H) / span;
        // The line spacing is the factor's times the height's (clamped): a step or two lands.
        for _ in 0..3 {
            let now = self.canvas_row_h_now();
            if now <= 0.0 || (now - want).abs() < 1e-4 {
                break;
            }
            self.view.canvas_v = super::edge_handles::clamp_canvas_v(self.view.canvas_v * want / now);
        }
        self.view.canvas_row_h = self.canvas_row_h_now();
        let cv = self.canvas_view();
        self.view.canvas_scroll_y = (cv.scroll_y + cv.y_of(top) - RULER_H).clamp(0.0, cv.max_scroll_y(h));
        self.save_zoom();
    }
}

#[cfg(test)]
mod tests;
