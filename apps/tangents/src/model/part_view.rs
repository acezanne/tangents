//! How the piano roll shows a part: what plays over the arrangement (its ticks, 0 to `total`),
//! placed against the part's own ticks.
//!
//! A window as long as the arrangement or shorter repeats from the part's anchor, so the roll
//! shows it tiled as heard: every repeat is the same notes, and an edit on any repeat edits the
//! one note under it. A longer window plays through the arrangement's loop wraps; the roll shows
//! one pass of it at a time, an arrangement's length (the "page" the playhead is in while
//! playing; stepped through by hand when stopped). Notes outside the window are not shown, and
//! no edit reaches them.

use crate::model::notes::NoteKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartView {
    /// The window: from, length (ticks into the part).
    pub from: i64,
    pub w: i64,
    /// Where in the arrangement the window's start falls (a short window's repeats).
    pub anchor: i64,
    /// The arrangement's length.
    pub total: i64,
    /// Which pass of a long window is shown (0 for a short one).
    pub page: i64,
}

impl PartView {
    /// A short window: repeated over the arrangement.
    pub fn tiled(&self) -> bool {
        self.w <= self.total
    }

    /// The passes a long window takes (1 for a short one).
    pub fn pages(&self) -> i64 {
        if self.tiled() { 1 } else { (self.w + self.total - 1) / self.total.max(1) }
    }

    /// Where the shown pass starts in the part.
    pub fn page_start(&self) -> i64 {
        if self.tiled() { self.from } else { self.from + self.page.clamp(0, self.pages() - 1) * self.total }
    }

    /// The part's ticks the roll shows: the window, or the pass of it (from, to).
    pub fn span(&self) -> (i64, i64) {
        let a = self.page_start();
        if self.tiled() { (a, a + self.w) } else { (a, (a + self.total).min(self.from + self.w)) }
    }

    /// The pass holding part tick `p` (a long window's).
    pub fn page_of(&self, p: i64) -> i64 {
        if self.tiled() { 0 } else { ((p - self.from) / self.total.max(1)).clamp(0, self.pages() - 1) }
    }

    /// The part's tick under arrangement tick `d` (none past the window's end on the last pass).
    pub fn part_at(&self, d: i64) -> Option<i64> {
        if self.tiled() {
            return Some(self.from + (d - self.anchor).rem_euclid(self.w.max(1)));
        }
        let (a, b) = self.span();
        let p = a + d;
        (d >= 0 && p < b).then_some(p)
    }

    /// Where part tick `p` shows in the arrangement: every repeat (none outside the window).
    pub fn shown(&self, p: i64) -> Vec<i64> {
        let (a, b) = self.span();
        if p < a || p >= b {
            return Vec::new();
        }
        if !self.tiled() {
            return vec![p - a];
        }
        let w = self.w.max(1);
        let mut d = (self.anchor + p - self.from).rem_euclid(w);
        let mut out = Vec::new();
        while d < self.total {
            out.push(d);
            d += w;
        }
        out
    }

    /// Note `n` of the part as shown (each repeat).
    pub fn show(&self, n: NoteKey) -> Vec<NoteKey> {
        self.shown(n.start).into_iter().map(|start| NoteKey { start, ..n }).collect()
    }

    /// The part's note under shown note `n` (none past the window).
    pub fn back(&self, n: NoteKey) -> Option<NoteKey> {
        self.part_at(n.start).map(|start| NoteKey { start, ..n })
    }
}

/// The shown notes of `notes` (the part's), in time order.
pub fn show_all(v: &PartView, notes: &[NoteKey]) -> Vec<NoteKey> {
    let mut out: Vec<NoteKey> = notes.iter().flat_map(|n| v.show(*n)).collect();
    out.sort_by_key(|n| (n.start, n.pitch));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: i64 = 1920;

    fn n(pitch: u8, start: i64) -> NoteKey {
        NoteKey { pitch, start, length: 240 }
    }

    #[test]
    fn a_long_window_shows_a_pass_at_a_time_and_edits_land_in_it() {
        // Bars 2 to 6 of the part (four bars) over a two-bar arrangement.
        let v = PartView { from: BAR, w: 4 * BAR, anchor: 0, total: 2 * BAR, page: 1 };
        assert_eq!(v.pages(), 2);
        assert_eq!(v.span(), (3 * BAR, 5 * BAR));
        assert_eq!(v.show(n(60, 3 * BAR + 10)), vec![n(60, 10)]);
        assert!(v.show(n(60, 2 * BAR)).is_empty(), "another pass's");
        assert_eq!(v.back(n(60, BAR)), Some(n(60, 4 * BAR)));
        assert_eq!(v.page_of(4 * BAR), 1);
        // Three bars over two: the last pass is one bar; nothing past the window.
        let v = PartView { w: 3 * BAR, page: 1, ..v };
        assert_eq!(v.span(), (3 * BAR, 4 * BAR));
        assert_eq!(v.back(n(60, BAR + 5)), None);
    }

    #[test]
    fn a_short_window_shows_tiled_and_every_repeat_is_the_one_note() {
        // Bar 3 of the part (one bar) over a four-bar arrangement.
        let v = PartView { from: 2 * BAR, w: BAR, anchor: 0, total: 4 * BAR, page: 0 };
        let shown = v.show(n(62, 2 * BAR + 480));
        assert_eq!(shown.iter().map(|s| s.start).collect::<Vec<_>>(), vec![480, BAR + 480, 2 * BAR + 480, 3 * BAR + 480]);
        for s in shown {
            assert_eq!(v.back(s), Some(n(62, 2 * BAR + 480)));
        }
        assert!(v.show(n(62, 0)).is_empty(), "outside the window: not shown");
        // Anchored half a bar in.
        let v = PartView { anchor: BAR / 2, ..v };
        assert_eq!(v.shown(2 * BAR), vec![BAR / 2, 3 * BAR / 2, 5 * BAR / 2, 7 * BAR / 2]);
        assert_eq!(v.part_at(0), Some(2 * BAR + BAR / 2));
    }
}
