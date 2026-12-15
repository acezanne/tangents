//! A graphics error that does not end the app. wgpu's default answer to a validation error
//! (a frame submitted with a staging buffer still mapped, say) is a panic, which inside the
//! window's event loop aborts the app. iced makes the device and does not hand it out; a custom
//! shader's pipeline is made with it, so a 1×1 shader widget that draws nothing sets the
//! device's handler when iced first prepares it: the error is written to the log and counted,
//! and the frame it spoiled is lost (the next one draws as usual).
//!
//! The app says so on its status line ([`take_new`]); the look-only instance fails its run on
//! any ([`count`]), so a scripted look still catches them.

use iced::wgpu;
use iced::widget::shader::{self, Pipeline, Primitive, Viewport};
use iced::{Element, Length, Rectangle, mouse};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

static ERRORS: AtomicU32 = AtomicU32::new(0);
static SEEN: AtomicU32 = AtomicU32::new(0);

/// Graphics errors so far.
pub fn count() -> u32 {
    ERRORS.load(Ordering::Relaxed)
}

/// How many came since the last call (for the status line).
pub fn take_new() -> u32 {
    let now = count();
    now.wrapping_sub(SEEN.swap(now, Ordering::Relaxed))
}

/// What to do with one: write it down and count it.
fn caught(e: &wgpu::Error) {
    ERRORS.fetch_add(1, Ordering::Relaxed);
    // To stderr too (`applog::line` writes both, never panicking on a missing console).
    crate::applog::line(&format!("graphics error (the frame was dropped): {e}"));
}

/// The widget: 1×1, draws nothing; it only has its pipeline made.
pub fn view<'a, M: 'a>() -> Element<'a, M> {
    shader::Shader::new(Guard).width(Length::Fixed(1.0)).height(Length::Fixed(1.0)).into()
}

struct Guard;

impl<M> shader::Program<M> for Guard {
    type State = ();
    type Primitive = Nothing;

    fn draw(&self, _: &(), _: mouse::Cursor, _: Rectangle) -> Nothing {
        Nothing
    }
}

#[derive(Debug)]
pub struct Nothing;

impl Primitive for Nothing {
    type Pipeline = Handler;

    fn prepare(&self, _: &mut Handler, _: &wgpu::Device, _: &wgpu::Queue, _: &Rectangle, _: &Viewport) {}
}

/// Made once per device (iced keeps pipelines per engine): sets the handler.
pub struct Handler;

impl Pipeline for Handler {
    fn new(device: &wgpu::Device, _: &wgpu::Queue, _: wgpu::TextureFormat) -> Self {
        device.on_uncaptured_error(Arc::new(|e: wgpu::Error| caught(&e)));
        Handler
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_errors_are_told_once() {
        let before = count();
        let _ = take_new();
        ERRORS.fetch_add(2, Ordering::Relaxed);
        assert_eq!(take_new(), 2);
        assert_eq!(take_new(), 0);
        assert_eq!(count(), before + 2);
    }
}
