//! A part of the app's state that can stand for another for a moment: the open project's studio,
//! player and project file, or the piano room's own (see `piano_room::doc`).
//!
//! [`Scoped`] holds the project's (`main`) and, while the room is there, the room's (`alt`).
//! Every access goes to `main`, except while the shared switch is on and there is an `alt`: then
//! to the `alt`. The room turns the switch on only while it builds its panel's sound controls
//! and while it handles their messages (see [`Scope`]), so the inspector's own code (its rows,
//! its bound controls, its handlers) runs unchanged against the room's document, and never
//! touches the project's.
//!
//! Its own functions are associated ones (`Scoped::alt(&x)`), so none hides a method of what it
//! holds.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Scoped<T> {
    scoped_main: T,
    scoped_alt: Option<T>,
    scoped_on: Arc<AtomicBool>,
}

impl<T> Scoped<T> {
    pub fn new(main: T, on: &Arc<AtomicBool>) -> Scoped<T> {
        Scoped { scoped_main: main, scoped_alt: None, scoped_on: Arc::clone(on) }
    }

    /// The room's, while there is one.
    pub fn alt(this: &Scoped<T>) -> Option<&T> {
        this.scoped_alt.as_ref()
    }

    pub fn alt_mut(this: &mut Scoped<T>) -> Option<&mut T> {
        this.scoped_alt.as_mut()
    }

    /// The room's put in (None: taken away); the one there before.
    pub fn set_alt(this: &mut Scoped<T>, alt: Option<T>) -> Option<T> {
        std::mem::replace(&mut this.scoped_alt, alt)
    }

    /// The project's, whatever the switch.
    pub fn main(this: &Scoped<T>) -> &T {
        &this.scoped_main
    }

    /// The project's, taken out.
    #[cfg(test)]
    pub fn into_main(this: Scoped<T>) -> T {
        this.scoped_main
    }

    /// The project's replaced; the one there before.
    pub fn set_main(this: &mut Scoped<T>, main: T) -> T {
        std::mem::replace(&mut this.scoped_main, main)
    }

    fn scoped(&self) -> bool {
        self.scoped_alt.is_some() && self.scoped_on.load(Ordering::Relaxed)
    }
}

impl<T> Deref for Scoped<T> {
    type Target = T;

    fn deref(&self) -> &T {
        match &self.scoped_alt {
            Some(a) if self.scoped() => a,
            _ => &self.scoped_main,
        }
    }
}

impl<T> DerefMut for Scoped<T> {
    fn deref_mut(&mut self) -> &mut T {
        if self.scoped()
            && let Some(a) = self.scoped_alt.as_mut()
        {
            return a;
        }
        &mut self.scoped_main
    }
}

/// The switch on until dropped (see the module notes). Scopes do not nest: the outer one
/// turns it off.
pub struct Scope {
    on: Arc<AtomicBool>,
    was: bool,
}

impl Scope {
    pub fn enter(on: &Arc<AtomicBool>) -> Scope {
        let was = on.swap(true, Ordering::Relaxed);
        Scope { on: Arc::clone(on), was }
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        self.on.store(self.was, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reaches_the_alt_only_while_there_is_one() {
        let on = Arc::new(AtomicBool::new(false));
        let mut s = Scoped::new(1, &on);
        {
            let _g = Scope::enter(&on);
            assert_eq!(*s, 1, "no alt: the main");
        }
        Scoped::set_alt(&mut s, Some(2));
        assert_eq!(*s, 1);
        {
            let _g = Scope::enter(&on);
            assert_eq!(*s, 2);
            *s += 10;
            {
                let _inner = Scope::enter(&on);
                assert_eq!(*s, 12);
            }
            assert_eq!(*s, 12, "an inner scope leaves it on");
        }
        assert_eq!(*s, 1, "off again");
        assert_eq!(Scoped::alt(&s), Some(&12));
        assert_eq!(*Scoped::main(&s), 1);
    }
}
