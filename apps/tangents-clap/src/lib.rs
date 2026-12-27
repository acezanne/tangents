//! tangents' own devices as CLAP plugins, for other hosts.
//!
//! One library (`tangents.clap` once installed) that offers the devices [`kinds::KINDS`] lists:
//! for now tg-plate, once as an effect and once as an instrument. What sounds is the device
//! itself, the same code tangents plays (`soundcraft_dsp`), so a plugin sounds as its device does
//! in the app at the same settings.
//!
//! **What a host gets.**
//! - Every control of the device as a parameter it can automate ([`params`]): choices as steps
//!   with their names, the rest in the device's own units, shown and typed as the app shows them.
//!   Those that span decades (a cutoff, the springs) go by their control's travel, so a host's
//!   own slider moves them as the app's does.
//! - Notes: the instrument is played by them; the effect is struck by them besides the sound that
//!   shakes it, in hosts that send notes to effects. Controllers and the pitch wheel go to the
//!   device as they come.
//! - Its settings, kept and brought back with the host's project or preset ([`state`]).
//! - How long it rings on after its input stops.
//!
//! - A window ([`window`]): the plate itself as the app draws it, live and in 3D, to knock, to
//!   set its springs off and to drag what is placed on it, or as the still schematic. What is
//!   dragged there the host hears of as parameter changes (and can record), and what the device
//!   does is seen there. Embedded in the host's own window (CLAP's `clap.gui`): on macOS, on
//!   Windows and on X11. The plate's panels, the controls under it and the gamepad are not in
//!   it yet; the host's own controls for the parameters do for those.
//!
//! **What it does not have yet.**
//! - The parameters that name other tracks of a tangents project (whose notes strike it, its
//!   knocks tracks): a host has no such tracks to name. They stay at "its own track", which in a
//!   host is the notes the host sends it. The instrument leaves out the transducer and the mix
//!   too, as its panel does in the app: nothing shakes it but its notes.
//! - The host's tempo and position (no device here follows them).
//!
//! **How it is put together.** [`device`] is the plugin without CLAP: the values both of a
//! host's threads see, and the device itself with its buffers, which only the audio thread has.
//! [`window`] is its window: the app's own view (`tangents::plugin_window`, the app as a
//! library) opened inside the host's by `iced_baseview`. [`ffi`] is CLAP's C interface over
//! them, and the only module with `unsafe` code. A further device is a row in [`kinds::KINDS`].
//!
//! **As VST3 and as Audio Units.** The same library is those too: `clap-wrapper` (its C++ and
//! the two formats' SDKs, compiled into the library) answers a VST3 or an Audio Unit host and
//! hands everything on to the CLAP plugins (`ffi::wrapped`), so nothing is written twice.
//! Packed, they are `tangents.vst3` and, on macOS only, `tangents.component`. A VST3 class's id
//! is made by the wrapper from the plugin's CLAP id; an Audio Unit's type, subtype and maker's
//! code are in `bundle.sh`. None of them may change once given out.
//!
//! A parameter change takes hold at the start of the block it arrives in, not at its sample.
//!
//! **To try it.** `cargo build --release -p tangents-clap`, then `apps/tangents-clap/bundle.sh
//! --install`: the library packed as `tangents.clap`, `tangents.vst3` and (macOS)
//! `tangents.component` and copied to this user's plugin folders, where hosts find them at their
//! next scan. tangents itself is such a host.

pub mod device;
#[allow(unsafe_code)]
mod ffi;
pub mod kinds;
pub mod params;
pub mod state;
pub mod window;

pub use ffi::clap_entry;
pub use ffi::wrapped::*;
