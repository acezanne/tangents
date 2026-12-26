//! The tangents program: all of it is in the library beside this file (see `lib.rs`).
//!
//! On Windows a release build is a GUI-subsystem program: no console window opens beside it (see
//! the library's description for what that means for its diagnostics).
// Release builds on Windows: the GUI subsystem, no console (debug builds keep theirs).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    tangents::run()
}
