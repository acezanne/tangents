//! The same library as a VST3 plugin and, on macOS, as Audio Units: `clap-wrapper`'s entry
//! points for those formats, which hand everything on to [`super::clap_entry`]. Nothing of the
//! plugins is written twice: parameters, settings, sound and window are the CLAP's.

#[cfg(target_os = "macos")]
pub use clap_wrapper::auv2::*;
pub use clap_wrapper::vst3::*;
