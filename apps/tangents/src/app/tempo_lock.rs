//! The lock beside the tempo: a tempo to come back to.
//!
//! - **Off**: a faint open lock. A click commits to the tempo as it is.
//! - **On**: a closed lock, lit, while the tempo is the committed one. A click switches it off.
//! - **Away**: an open lock, accented, while the tempo differs (whatever changed it: the lock
//!   compares, it never holds the tempo). A click goes back to the committed tempo, an ordinary
//!   tempo change (one undo step, heard while playing).
//!
//! The committed tempo is saved with the project (`ProjectFile::tempo_lock`), not an undo step.

use super::{Tangents, fmt_bpm};

/// Tempos nearer than this are the same (the field shows less).
const SAME: f64 = 1e-3;

/// What the lock shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lock {
    Off,
    On,
    /// The tempo is another than the committed one (this).
    Away(f64),
}

impl Lock {
    pub fn of(committed: Option<f64>, bpm: f64) -> Lock {
        match committed {
            None => Lock::Off,
            Some(c) if (c - bpm).abs() < SAME => Lock::On,
            Some(c) => Lock::Away(c),
        }
    }

    pub fn tip(self) -> String {
        match self {
            Lock::Off => "commit to this tempo".into(),
            Lock::On => "committed to this tempo: changes are temporary\nclick to switch the lock off".into(),
            Lock::Away(c) => format!("back to {} bpm", fmt_bpm(c)),
        }
    }
}

impl Tangents {
    pub(super) fn tempo_lock(&self) -> Lock {
        Lock::of(self.projects.meta.tempo_lock, self.studio.bpm())
    }

    pub(super) fn tempo_lock_click(&mut self) {
        // A tempo being typed is done.
        self.finish_typing();
        match self.tempo_lock() {
            Lock::Off => self.projects.set_tempo_lock(Some(self.studio.bpm())),
            Lock::On => self.projects.set_tempo_lock(None),
            Lock::Away(c) => {
                let r = self.studio.action("tempo", |s, k| s.set_tempo(k, c));
                self.report(r);
                self.tempo_text = fmt_bpm(self.studio.bpm());
            }
        }
    }
}

/// Screenshot steps (see `look`): `tempo-lock` (a click on the lock), `tempo-up` (the tempo 8
/// faster).
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    use super::Message;
    let _ = match name {
        "tempo-lock" => app.update(Message::TempoLock),
        "tempo-up" => app.update(Message::TempoStep(8.0)),
        _ => return None,
    };
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;

    #[test]
    fn the_lock_commits_goes_back_and_switches_off() {
        let mut a = crate::app::roll::tests_support::app();
        let click = |a: &mut Tangents| drop(a.update(Message::TempoLock));
        let base = a.studio.bpm();
        assert_eq!(a.tempo_lock(), Lock::Off);
        let _ = a.update(Message::TempoStep(1.0));
        assert_eq!(a.tempo_lock(), Lock::Off, "off, the tempo is anyone's");
        let _ = a.update(Message::TempoStep(-1.0));
        a.studio.reset_history();
        click(&mut a);
        assert_eq!(a.tempo_lock(), Lock::On);
        assert!(!a.studio.engine.can_undo(), "no undo step");
        // Changed, however: away; the committed tempo stays.
        let _ = a.update(Message::TempoStep(7.0));
        assert_eq!(a.tempo_lock(), Lock::Away(base));
        assert_eq!(a.tempo_lock().tip(), format!("back to {} bpm", fmt_bpm(base)));
        let _ = a.update(Message::TempoInput("90".into()));
        let _ = a.update(Message::TempoDone);
        click(&mut a);
        assert_eq!((a.tempo_lock(), a.studio.bpm(), a.tempo_text.clone()), (Lock::On, base, fmt_bpm(base)));
        // Going back is a tempo change like another.
        let _ = a.update(Message::Undo);
        assert_eq!((a.tempo_lock(), a.studio.bpm()), (Lock::Away(base), 90.0));
        let _ = a.update(Message::Redo);
        assert_eq!(a.tempo_lock(), Lock::On);
        click(&mut a);
        assert_eq!((a.tempo_lock(), a.studio.bpm()), (Lock::Off, base));
        // Typed and not yet done: the click takes what is typed.
        let _ = a.update(Message::TempoInput("101".into()));
        click(&mut a);
        assert_eq!((a.tempo_lock(), a.studio.bpm()), (Lock::On, 101.0));
    }

    #[test]
    fn in_the_window_the_lock_is_pressed_and_the_snap_toggle_keeps_its_room() {
        use crate::ui::toolbar::{SNAP_ID, TEMPO_LOCK_ID};
        #[derive(Default)]
        struct Seen(Option<iced::Rectangle>, Option<iced::Rectangle>);
        impl iced::advanced::widget::Operation for Seen {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
                operate(self);
            }
            fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle) {
                if id == Some(&iced::advanced::widget::Id::new(TEMPO_LOCK_ID)) {
                    self.0 = Some(bounds);
                }
                if id == Some(&iced::advanced::widget::Id::new(SNAP_ID)) {
                    self.1 = Some(bounds);
                }
            }
        }
        for size in ["960x640", "1440x900"] {
            let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
                eprintln!("no GPU: skipped");
                return;
            };
            look.step(&format!("size={size}")).unwrap();
            look.settle(&[]);
            let mut seen = Seen::default();
            look.operate(&mut seen);
            assert!(seen.1.is_some(), "{size}: snap still there");
            let r = seen.0.expect("the lock");
            assert!(r.width >= 11.0, "{size}: {r:?}");
            look.step(&format!("click={},{}", r.center_x(), r.center_y())).unwrap();
            assert_eq!(look.app.tempo_lock(), Lock::On, "{size}");
        }
    }

    #[test]
    fn it_goes_back_while_playing() {
        let mut a = crate::app::roll::tests_support::app();
        let base = a.studio.bpm();
        let _ = a.update(Message::TempoLock);
        a.toggle_play();
        let _ = a.update(Message::TempoStep(5.0));
        let _ = a.update(Message::TempoLock);
        assert!(a.player.is_playing());
        assert_eq!((a.tempo_lock(), a.studio.bpm()), (Lock::On, base));
        a.player.stop();
    }

    #[test]
    fn the_committed_tempo_is_saved_and_an_older_project_has_none() {
        use crate::model::project::ProjectFile;
        let mut a = crate::app::roll::tests_support::app();
        let _ = a.update(Message::TempoLock);
        let _ = a.update(Message::TempoStep(5.0));
        let text = serde_json::to_string(&a.projects.meta).unwrap();
        let back: ProjectFile = serde_json::from_str(&text).unwrap();
        assert_eq!(Lock::of(back.tempo_lock, a.studio.bpm()), a.tempo_lock());
        assert!(matches!(a.tempo_lock(), Lock::Away(_)));
        // The lock off is not written: a file from before reads the same.
        a.projects.set_tempo_lock(None);
        let old = serde_json::to_string(&a.projects.meta).unwrap();
        assert!(!old.contains("tempo_lock"));
        assert_eq!(serde_json::from_str::<ProjectFile>(&old).unwrap().tempo_lock, None);
    }
}
