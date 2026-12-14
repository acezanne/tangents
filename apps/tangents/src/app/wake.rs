//! A wake-up for the app from other threads: something arrived that the next upkeep tick should
//! see (a gamepad button, a phone's move, a key on a MIDI keyboard), so the app ticks now instead
//! of polling quickly all the time for it. Every tick redraws the whole window, so a quick poll
//! of something that mostly does nothing costs as much as an animation (see `idle_tests`).
//!
//! [`Waker::ping`] from any thread; the app's subscription ([`Wake::subscription`]) turns the
//! pings into ticks. Pings coalesce: one waits until the app has ticked ([`Wake::woke`]), so a
//! burst of moves makes a tick a frame or so, never a queue of them.

use iced::Subscription;
use iced::futures::channel::mpsc;
use iced::futures::stream::{self, Stream, StreamExt};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

struct Inner {
    tx: mpsc::UnboundedSender<()>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<()>>>,
    /// A ping was sent and the app has not ticked since.
    pending: AtomicBool,
}

/// The app's side: its subscription, and the tick that clears the pending ping.
pub struct Wake(Arc<Inner>);

/// What other threads hold: pings the app.
#[derive(Clone)]
pub struct Waker(Arc<Inner>);

impl Waker {
    pub fn ping(&self) {
        if !self.0.pending.swap(true, Ordering::AcqRel) {
            let _ = self.0.tx.unbounded_send(());
        }
    }
}

impl Default for Wake {
    fn default() -> Self {
        let (tx, rx) = mpsc::unbounded();
        Wake(Arc::new(Inner { tx, rx: Mutex::new(Some(rx)), pending: AtomicBool::new(false) }))
    }
}

impl Wake {
    pub fn waker(&self) -> Waker {
        Waker(Arc::clone(&self.0))
    }

    /// The app ticked: the next ping wakes it again.
    pub fn woke(&self) {
        self.0.pending.store(false, Ordering::Release);
    }

    /// Whether a ping waits for the app (tests).
    #[cfg(test)]
    pub fn pending(&self) -> bool {
        self.0.pending.load(Ordering::Acquire)
    }

    /// A unit each time a ping arrives (one stream for the app's life: the subscription keeps
    /// its identity, so it is made once).
    pub fn subscription(&self) -> Subscription<()> {
        Subscription::run_with(Key(Arc::clone(&self.0)), pings)
    }
}

/// The subscription's identity: the wake itself.
struct Key(Arc<Inner>);

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (Arc::as_ptr(&self.0) as usize).hash(state);
    }
}

fn pings(k: &Key) -> impl Stream<Item = ()> + use<> {
    let rx = k.0.rx.lock().unwrap_or_else(PoisonError::into_inner).take();
    stream::iter(rx).flatten()
}

#[cfg(test)]
mod tests {
    use super::Wake;

    #[test]
    fn pings_coalesce_until_the_app_ticks() {
        let w = Wake::default();
        let k = w.waker();
        assert!(!w.pending());
        k.ping();
        k.ping();
        assert!(w.pending());
        let mut rx = w.0.rx.lock().unwrap().take().unwrap();
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err(), "one ping for the burst");
        w.woke();
        k.ping();
        assert!(rx.try_recv().is_ok());
    }
}
