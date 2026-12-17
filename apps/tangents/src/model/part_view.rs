//! How the piano roll shows a part: what plays over the arrangement (its ticks, 0 to `total`),
//! placed against the part's own ticks.
//!
//! A window as long as the arrangement or shorter repeats from the part's anchor, so the roll
//! shows it tiled as heard: every repeat is the same notes, and an edit on any repeat edits the
//! one note under it. A longer window plays through the arrangement's loop wraps; the roll shows
//! one pass of it at a time, an arrangement's length: while playing, the stretch the pass heard
//! plays (`PartView::heard`, round the window's end when it is not a whole number of passes
//! long); stopped, a "page", stepped through by hand. The passes are counted from its start (where
//! it begins when the arrangement plays from the top: `-anchor` into the window, see
//! `settings::Part::start`), so a pass may run on over the window's end into its beginning.
//! Notes outside the window are not shown, and no edit reaches them.

use crate::model::notes::NoteKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartView {
    /// The window: from, length (ticks into the part).
    pub from: i64,
    pub w: i64,
    /// Where in the arrangement the window's start falls (a short window's repeats; a long one's
    /// start, read the other way round).
    pub anchor: i64,
    /// The arrangement's length.
    pub total: i64,
    /// Which pass of a long window is shown (0 for a short one).
    pub page: i64,
    /// While playing: the arrangement's pass being heard (0: the first since play), shown as
    /// it sounds. A long window runs on through the loop wraps, so pass `k` begins `k` whole
    /// arrangements into it, round its end into its beginning: unless the window is a whole
    /// number of arrangements long, that is not where a page begins (a 56-bar part over 55
    /// bars: the second pass hears bar 56, then bars 1 to 54). None: the page.
    pub heard: Option<i64>,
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

    /// Where playback begins in the window from the top (ticks into it).
    fn start(&self) -> i64 {
        (-self.anchor).rem_euclid(self.w.max(1))
    }

    /// How far into the loop (from its start) the shown pass begins.
    fn pass_at(&self) -> i64 {
        match self.heard {
            Some(k) => k.saturating_mul(self.total).rem_euclid(self.w.max(1)),
            None => self.page.clamp(0, self.pages() - 1) * self.total,
        }
    }

    /// How much of the arrangement the shown pass covers: all of it while heard (round the
    /// window's end into its beginning), else up to the window's end.
    fn reach(&self) -> i64 {
        if self.heard.is_some() { self.total } else { self.total.min(self.w - self.pass_at()) }
    }

    /// The part's tick `rel` ticks on from the loop's start.
    fn tick(&self, rel: i64) -> i64 {
        self.from + (self.start() + rel).rem_euclid(self.w.max(1))
    }

    /// The part's ticks the roll shows: the window, or the pass of it (from, to; a pass running
    /// on past the window's end goes `to` past it, the rest from the window's beginning).
    pub fn span(&self) -> (i64, i64) {
        if self.tiled() {
            return (self.from, self.from + self.w);
        }
        let a = self.tick(self.pass_at());
        (a, a + self.reach())
    }

    /// The pass holding part tick `p` (a long window's).
    pub fn page_of(&self, p: i64) -> i64 {
        if self.tiled() { 0 } else { ((p - self.from - self.start()).rem_euclid(self.w.max(1)) / self.total.max(1)).clamp(0, self.pages() - 1) }
    }

    /// The part's tick under arrangement tick `d` (none past the window's end on the last pass).
    pub fn part_at(&self, d: i64) -> Option<i64> {
        if self.tiled() {
            return Some(self.from + (d - self.anchor).rem_euclid(self.w.max(1)));
        }
        (d >= 0 && d < self.reach()).then(|| self.tick(self.pass_at() + d))
    }

    /// Where part tick `p` shows in the arrangement: every repeat (none outside the window).
    pub fn shown(&self, p: i64) -> Vec<i64> {
        if p < self.from || p >= self.from + self.w {
            return Vec::new();
        }
        let w = self.w.max(1);
        if !self.tiled() {
            let d = (p - self.from - self.start() - self.pass_at()).rem_euclid(w);
            return if (0..self.reach()).contains(&d) { vec![d] } else { Vec::new() };
        }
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

    /// Where in the arrangement (ticks, on the shown pass) the window begins anew: where its
    /// beginning sounds, if it does not at the top (the roll's flags, see `app::parts`).
    pub fn beginnings(&self) -> Vec<i64> {
        if self.start() == 0 {
            return Vec::new();
        }
        self.shown(self.from)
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
        let v = PartView { from: BAR, w: 4 * BAR, anchor: 0, total: 2 * BAR, page: 1, heard: None };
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
    fn a_long_windows_passes_count_from_its_start() {
        // Sixteen bars over two, its start at bar 15 (anchor two bars): the first pass is bars
        // 15 and 16, the second bars 1 and 2, where the window begins anew.
        let v = PartView { from: 0, w: 16 * BAR, anchor: 2 * BAR, total: 2 * BAR, page: 0, heard: None };
        assert_eq!(v.pages(), 8);
        assert_eq!(v.span(), (14 * BAR, 16 * BAR));
        assert_eq!(v.part_at(10), Some(14 * BAR + 10));
        assert_eq!(v.show(n(60, 15 * BAR)), vec![n(60, BAR)]);
        assert_eq!(v.page_of(0), 1);
        assert!(v.beginnings().is_empty(), "not on the first pass");
        let v = PartView { page: 1, ..v };
        assert_eq!(v.show(n(60, 0)), vec![n(60, 0)]);
        assert_eq!(v.beginnings(), vec![0]);
        // A start a bar and a half in over three bars: a pass runs on over the window's end.
        let v = PartView { from: BAR, w: 3 * BAR, anchor: 3 * BAR / 2, total: 2 * BAR, page: 0, heard: None };
        assert_eq!(v.span(), (BAR + 3 * BAR / 2, BAR + 7 * BAR / 2));
        assert_eq!(v.part_at(BAR + BAR / 2), Some(BAR), "past the window's end: its beginning");
        assert_eq!(v.beginnings(), vec![3 * BAR / 2]);
        assert_eq!(v.back(n(1, 3 * BAR / 2)), Some(n(1, BAR)));
        let v = PartView { page: 1, ..v };
        assert_eq!(v.span(), (3 * BAR / 2, 5 * BAR / 2));
        assert_eq!(v.part_at(BAR), None, "the loop ends half a bar into the last pass");
    }

    #[test]
    fn a_pass_heard_is_shown_as_it_sounds_round_the_windows_end() {
        // Seven bars over five, from the top: the second pass hears bars 6 and 7, then 1 to 3;
        // the third bars 4 to 7, then 1 (pages would show bars 6 and 7, then nothing).
        let v = PartView { from: 0, w: 7 * BAR, anchor: 0, total: 5 * BAR, page: 1, heard: Some(1) };
        assert_eq!(v.span(), (5 * BAR, 10 * BAR), "on past the window's end into its beginning");
        assert_eq!(v.part_at(10), Some(5 * BAR + 10));
        assert_eq!(v.part_at(2 * BAR + 10), Some(10), "bar 1 at the pass's third bar");
        assert_eq!(v.show(n(60, 0)), vec![n(60, 2 * BAR)]);
        assert_eq!(v.show(n(60, 6 * BAR)), vec![n(60, BAR)]);
        assert_eq!(v.show(n(60, 3 * BAR)), Vec::new(), "not heard in this pass");
        assert_eq!(v.back(n(60, 2 * BAR)), Some(n(60, 0)));
        let v = PartView { heard: Some(2), ..v };
        assert_eq!(v.part_at(0), Some(3 * BAR));
        assert_eq!(v.part_at(4 * BAR), Some(0));
        // A pass that is a page shows as the page does.
        let paged = PartView { heard: None, page: 0, ..v };
        assert_eq!(PartView { heard: Some(0), ..paged }.span(), paged.span());
        assert_eq!(PartView { heard: Some(7), ..paged }.span(), paged.span(), "seven passes later the window is back at its start");
    }

    #[test]
    fn a_short_window_shows_tiled_and_every_repeat_is_the_one_note() {
        // Bar 3 of the part (one bar) over a four-bar arrangement.
        let v = PartView { from: 2 * BAR, w: BAR, anchor: 0, total: 4 * BAR, page: 0, heard: None };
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
