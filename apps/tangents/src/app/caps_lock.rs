//! Whether caps lock is on, as the system has it: on macOS through AppKit's class method for the
//! modifier flags in force now (`NSEvent.modifierFlags`, a safe binding: no `unsafe`), whichever
//! app was in front when it was pressed. Elsewhere nothing is read here, and note input counts the
//! lock's own key presses (see `computer_keys`).

pub fn read() -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSEvent, NSEventModifierFlags};
        Some(NSEvent::modifierFlags_class().contains(NSEventModifierFlags::CapsLock))
    }
    #[cfg(not(target_os = "macos"))]
    None
}
