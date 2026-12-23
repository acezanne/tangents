//! The view follows the playhead: while playing, a playhead that leaves the arrangement's view
//! brings the page it is on (`Viewport::following`); not while something is dragged. The
//! toolbar's toggle beside the loop switch turns it off (kept in the preferences, on by default,
//! no undo step): then the view moves only by hand.

use super::Tangents;

impl Tangents {
    /// Each tick.
    pub(super) fn follow_playhead(&mut self) {
        let held = self.drag.is_some() || self.canvas.drag.is_some() || self.lane_drag.is_some() || self.view.glide.is_some();
        if !self.view.follow_off && self.player.is_playing() && !held && self.view.avail_w > 0.0 {
            self.view.vp = self.view.vp.following(self.head_ticks(), self.studio.total_ticks(), self.view.avail());
        }
    }

    pub(super) fn toggle_follow(&mut self) {
        self.view.follow_off = !self.view.follow_off;
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.follow_off = self.view.follow_off;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::roll::tests_support::app;
    use crate::app::{Message, Projects, Tangents};
    use crate::model::project::{Prefs, Store};

    /// Eight bars, one of them wide in the view, playing.
    fn playing(mut a: Tangents) -> Tangents {
        a.studio.action("bars", |s, k| s.set_bars(k, 8)).unwrap();
        a.sync();
        a.view.avail_w = 600.0;
        a.view.needs_fit = false;
        a.view.vp = crate::model::viewport::Viewport { px_per_beat: 120.0, scroll_x: 0.0 };
        a.player.update_session(a.studio.engine.session_arc());
        a.player.play(0, None, None);
        assert!(a.player.is_playing());
        a
    }

    fn head_at(a: &mut Tangents, bar: i64) {
        a.player.locate(a.studio.samples_at(bar * a.studio.ticks_per_bar()));
        a.follow_playhead();
    }

    #[test]
    fn on_by_default_the_view_pages_and_off_it_stays_put() {
        let mut a = playing(app());
        assert!(!a.view.follow_off);
        head_at(&mut a, 3);
        let paged = a.view.vp;
        assert!(paged.scroll_x > 0.0, "on: the page the playhead is on");
        let step = a.studio.engine.undo_label().map(str::to_string);
        // Scrolled by hand: the toggle is as it was.
        a.view.vp.scroll_x = 0.0;
        assert!(!a.view.follow_off);
        let _ = a.update(Message::ToggleFollow);
        assert!(a.view.follow_off);
        assert_eq!(a.studio.engine.undo_label().map(str::to_string), step, "no undo step");
        for bar in 1..8 {
            head_at(&mut a, bar);
            assert_eq!(a.view.vp.scroll_x, 0.0, "off: bar {bar}");
        }
        let _ = a.update(Message::ToggleFollow);
        head_at(&mut a, 3);
        assert_eq!(a.view.vp, paged);
    }

    #[test]
    fn it_is_kept_and_old_preferences_read_as_on() {
        assert!(!serde_json::from_str::<Prefs>("{}").unwrap().follow_off);
        let dir = crate::tempdir::TempDir::new("tangents-follow");
        let store = || Some(Store::new(dir.to_path_buf()));
        let boot = || {
            let (studio, projects, _) = Projects::boot(store());
            Tangents::with(studio, projects)
        };
        let mut a = boot();
        let _ = a.update(Message::ToggleFollow);
        assert!(store().unwrap().prefs().follow_off);
        drop(a);
        assert!(boot().view.follow_off);
    }
}
