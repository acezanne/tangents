//! Tracks' heights by hand: the handle in a track's header (its fold chevron, colour dot and
//! name) dragged up or down resizes the track's lane or grid under it, its bottom held where it
//! is and the header following the pointer (up: taller; the tracks' area scrolls along when it
//! scrolls); a click there still folds or unfolds it (at once), a double click gives the track
//! back its own height and its fold as it was before (its first click folded or opened it at
//! once; the second undoes that). Drum, audio and piano roll tracks alike.
//!
//! What scales: a drum track's rows (a drum track with a height of its own keeps it whatever
//! the vertical zoom; the others follow the zoom's drum factor, `View::drum_v`), an audio
//! track's waveform and its channels' bands (a height of its own wins over the room a
//! multitrack group grows to), a piano roll lane's pitch range (its rows keep their height,
//! more or fewer of them show).
//!
//! Room for them is made rather than scrolled for (the canvas gives way, then other tracks fold:
//! see `fit_lanes`).
//!
//! The heights are kept per track in the tangents file (`ProjectFile::heights`): a view
//! setting, never an undo step; folding keeps them, and "fit" leaves them alone.

use super::{Message, Tangents};
use crate::model::drums::{HEADER_H, OVERVIEW_H};
use crate::ui::drag_value::drag_value;
use iced::Element;
use soundcraft_engine::model::TrackId;

/// What the handle says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HeightMsg {
    /// Dragged by this much (points, down positive) since the last one.
    Drag(f32),
    End,
    /// A double click: its own height again, and the fold its first click toggled (passed on at
    /// once) toggled back.
    Double,
    /// An alt-click: this track open, every other one folded (see `fit_lanes`).
    Solo,
}

/// Points the pointer moves before a press on the handle is a drag (not a click).
pub const SLOP: f32 = 4.0;

/// A drum row's height by hand, at least and at most.
pub const DRUM_ROW_MIN: f32 = 6.0;
pub const DRUM_ROW_MAX: f32 = 48.0;
/// An audio lane's height by hand.
pub const AUDIO_MIN: f32 = 32.0;
pub const AUDIO_MAX: f32 = 320.0;
/// A piano roll lane's height by hand (its strip not counted).
pub const ROLL_MIN: f32 = 64.0;
pub const ROLL_MAX: f32 = 640.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Drums,
    Audio,
    Roll,
}

/// A resize under way: the track, its height when it began, how far the pointer has gone, and
/// whether the tracks' area scrolled then (it keeps that shape until the drag ends, so the
/// handle keeps its press: see `Tangents::drum_area`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resize {
    pub track: u64,
    pub from: f32,
    pub moved: f32,
    pub scrolls: bool,
}

/// Track `t`'s handle around `content` (its chevron button): drag to resize, click to fold,
/// double click for its own height, alt-click to open it alone. The cursor says it resizes.
pub fn handle<'a>(content: impl Into<Element<'a, Message>>, t: u64) -> Element<'a, Message> {
    drag_value(content, move |dy, _| Message::TrackHeight(t, HeightMsg::Drag(dy)), Message::TrackHeight(t, HeightMsg::End))
        .slop(SLOP)
        .on_double(Message::TrackHeight(t, HeightMsg::Double))
        .on_alt(Message::TrackHeight(t, HeightMsg::Solo))
        .into()
}

impl Tangents {
    pub(super) fn lane_kind(&self, t: TrackId) -> Option<Kind> {
        if self.audio.iter().any(|a| a.track == t) {
            Some(Kind::Audio)
        } else if self.studio.roll_tracks().iter().any(|i| i.track == t) {
            Some(Kind::Roll)
        } else if self.studio.drum_tracks().iter().any(|d| d.track == t) {
            Some(Kind::Drums)
        } else {
            None
        }
    }

    /// The tracks with a handle, as their lanes are under the editor, top to bottom.
    pub(super) fn lane_tracks(&self) -> Vec<TrackId> {
        let audio = self.audio.iter().map(|a| a.track);
        let rolls = self.studio.roll_tracks().into_iter().map(|i| i.track);
        audio.chain(rolls).chain(self.studio.drum_tracks().into_iter().map(|d| d.track)).collect()
    }

    /// The least and most track `t`'s lane or grid may be by hand.
    fn height_range(&self, t: TrackId, kind: Kind) -> (f32, f32) {
        match kind {
            Kind::Drums => {
                let n = self.drum_rows(t).len().max(1) as f32;
                (n * DRUM_ROW_MIN, n * DRUM_ROW_MAX)
            }
            Kind::Audio => (AUDIO_MIN, AUDIO_MAX),
            Kind::Roll => (ROLL_MIN, ROLL_MAX),
        }
    }

    /// Drum track `t`'s row height: from its own height if it has one, else the zoom's.
    pub(super) fn drum_row_h_of(&self, t: TrackId) -> f32 {
        let n = self.drum_rows(t).len().max(1) as f32;
        let own = self.drum_row_own_h(t);
        // (What its grid gives the automation strips for want of room.)
        self.autos.grid_gives.get(&t.0).map_or(own, |g| (own - g / n).max(DRUM_ROW_MIN))
    }

    fn drum_row_own_h(&self, t: TrackId) -> f32 {
        let n = self.drum_rows(t).len().max(1) as f32;
        let strip = self.link_strip_h(t);
        match self.projects.height_of(t) {
            Some(h) => ((h - strip) / n).clamp(DRUM_ROW_MIN, DRUM_ROW_MAX),
            // (The links' strip comes off the rows, so a track is as tall with links as without
            // and nothing moves under the pointer when the first are made.)
            None if strip > 0.0 => ((self.drum_row_h() * n - strip) / n).max(DRUM_ROW_MIN),
            None => self.drum_row_h(),
        }
    }

    /// Audio track `t`'s lane's height unfolded: its own, or a group's (or a multitrack take's
    /// while it records), which grows a little with its channels so their bands stay readable.
    pub(super) fn audio_body_h(&self, t: TrackId) -> f32 {
        let own = self.audio_own_h(t);
        self.autos.grid_gives.get(&t.0).map_or(own, |g| (own - g).max(AUDIO_MIN.min(own)))
    }

    fn audio_own_h(&self, t: TrackId) -> f32 {
        if let Some(h) = self.projects.height_of(t) {
            return h.clamp(AUDIO_MIN, AUDIO_MAX);
        }
        let live = self.rec.take.as_ref().filter(|k| k.track == t).and_then(|k| k.multi.as_ref()).map(Vec::len);
        let n = live.or_else(|| self.multi_of(t).map(|g| g.chans.len())).unwrap_or(1);
        crate::ui::audio_lane::stacked_height(false, n)
    }

    /// Piano roll lane `t`'s height unfolded (its strip not counted).
    pub(super) fn roll_body_h(&self, t: TrackId) -> f32 {
        let own = self.projects.height_of(t).map_or(super::roll_tracks::LANE_H, |h| h.clamp(ROLL_MIN, ROLL_MAX));
        let gives = self.autos.grid_gives.get(&t.0).copied().unwrap_or(0.0);
        (own - gives).max(ROLL_MIN) - self.link_strip_h(t)
    }

    /// Track `t`'s lane or grid height unfolded, its links' strip with it.
    fn body_h(&self, t: TrackId, kind: Kind) -> f32 {
        match kind {
            Kind::Drums => self.drum_rows(t).len() as f32 * self.drum_row_h_of(t) + self.link_strip_h(t),
            Kind::Audio => self.audio_body_h(t),
            Kind::Roll => self.roll_body_h(t) + self.link_strip_h(t),
        }
    }

    /// Track `t`'s height under its header as it shows now (folded or not), the helpers that
    /// may sit under the header not counted.
    pub(super) fn track_h(&self, t: TrackId) -> f32 {
        let Some(kind) = self.lane_kind(t) else { return 0.0 };
        let folded = match kind {
            Kind::Drums => self.drum_folded(t.0),
            Kind::Audio => self.audio_folded(t.0),
            Kind::Roll => self.rolls_ui.folded.contains(&t.0),
        };
        match (kind, folded) {
            (Kind::Audio, true) => crate::ui::audio_lane::FOLDED_H,
            (_, true) => OVERVIEW_H,
            (Kind::Roll, false) => self.roll_body_h(t) + super::roll_tracks::STRIP_H + self.link_strip_h(t),
            (_, false) => self.body_h(t, kind),
        }
    }

    /// [`Self::track_h`] and the automation strip under it (see `auto_strip`; none folded).
    pub(super) fn lane_h(&self, t: TrackId) -> f32 {
        let strip = match self.lane_kind(t) {
            Some(Kind::Drums) => !self.drum_folded(t.0),
            Some(Kind::Roll) => !self.rolls_ui.folded.contains(&t.0),
            Some(Kind::Audio) => !self.audio_folded(t.0),
            None => false,
        };
        self.track_h(t) + if strip { self.auto_strip_h(t.0) } else { 0.0 }
    }

    /// The drum, audio and piano roll tracks' height, headers and all.
    pub(super) fn lanes_h(&self) -> f32 {
        self.lane_tracks().into_iter().map(|t| HEADER_H + self.lane_h(t)).sum()
    }

    /// Track `t`'s height set by hand to `h` (within its range); None: its own again.
    pub(super) fn set_track_height(&mut self, t: TrackId, h: Option<f32>) {
        let Some(kind) = self.lane_kind(t) else { return };
        let (lo, hi) = self.height_range(t, kind);
        self.projects.set_height(t, h.map(|h| h.clamp(lo, hi)));
    }

    /// A handle's message; a drag returns the scroll that keeps the track's bottom in place.
    pub(super) fn height_msg(&mut self, t: u64, m: HeightMsg) -> iced::Task<Message> {
        let track = TrackId(t);
        let Some(kind) = self.lane_kind(track) else { return iced::Task::none() };
        match m {
            HeightMsg::Drag(dy) => {
                let shown = self.lane_h(track);
                let r = match self.view.resizing.filter(|r| r.track == t) {
                    Some(r) => r,
                    None => {
                        // A folded track opens and grows from its least height.
                        let folded = match kind {
                            Kind::Drums => self.drum_folded(t),
                            Kind::Audio => self.audio_folded(t),
                            Kind::Roll => self.rolls_ui.folded.contains(&t),
                        };
                        let from = if folded {
                            match kind {
                                Kind::Drums => self.toggle_fold(false, t),
                                Kind::Audio => self.toggle_fold(true, t),
                                Kind::Roll => self.rolls_ui.folded.retain(|x| *x != t),
                            }
                            self.height_range(track, kind).0
                        } else {
                            self.body_h(track, kind)
                        };
                        Resize { track: t, from, moved: 0.0, scrolls: self.lanes_scroll.get() }
                    }
                };
                // The header follows the pointer, the bottom stays: up is taller.
                let r = Resize { moved: r.moved - dy, ..r };
                self.view.resizing = Some(r);
                self.autos.grid_gives.remove(&t);
                self.set_track_height(track, Some(r.from + r.moved));
                // Room made for it: the canvas gives way, then tracks above it fold (see
                // `fit_lanes`); what they gave is taken off the scroll below.
                self.lane_notice();
                let folded = self.fit_lanes();
                // Nothing more to fold and the area not scrolling (its shape is kept while
                // dragged): the track grows no further than the room there is.
                let over = self.lanes_natural_h() - self.lanes_room(self.editors_h.get());
                if !r.scrolls && self.editors_h.get() > 0.0 && over > super::fit_lanes::SLACK {
                    let body = self.body_h(track, kind);
                    self.set_track_height(track, Some((body - over).max(r.from.min(body))));
                }
                // Laid out from the top, a scrolling area moves by what the track grew (one
                // that does not scroll sits on the window's bottom: its tracks' bottoms stay).
                let grew = self.lane_h(track) - shown - folded;
                if r.scrolls && grew.abs() > f32::EPSILON {
                    let by = iced::widget::operation::AbsoluteOffset { x: 0.0, y: grew };
                    return iced::widget::operation::scroll_by(iced::advanced::widget::Id::new(super::pad_keys::LANES), by);
                }
            }
            HeightMsg::End => self.view.resizing = None,
            HeightMsg::Double => {
                self.view.resizing = None;
                self.projects.set_height(track, None);
                match kind {
                    Kind::Drums => self.toggle_fold(false, t),
                    Kind::Audio => self.toggle_fold(true, t),
                    Kind::Roll => {
                        if self.rolls_ui.folded.contains(&t) {
                            self.rolls_ui.folded.retain(|x| *x != t);
                        } else {
                            self.rolls_ui.folded.push(t);
                        }
                    }
                }
            }
            HeightMsg::Solo => {
                self.view.resizing = None;
                self.solo_lane(track);
            }
        }
        iced::Task::none()
    }
}

#[cfg(test)]
mod tests;
