//! Devices that are not ready for everyone: tg-pop and tg-workshop are offered only in builds with
//! the `workshop` feature (`cargo run --release -p tangents --features workshop`; `dev-tools` has
//! it too). The packaged builds are made without it.
//!
//! Only the offer goes: the devices themselves are always there, so a project that uses one
//! opens and sounds the same in every build, and its panel shows. What is offered from a list
//! goes through [`offered`]; tests see everything.

use soundcraft_dsp::plugins::{pop::POP_ID, workshop::WORKSHOP_ID};

/// Whether this build offers them.
pub const SHOWN: bool = cfg!(any(test, feature = "workshop"));

/// Whether this build offers the plugin wall (`app::wall`): its button in the toolbar and its
/// key. (Not in tests: the toolbar's measured layouts are those of the packaged builds.)
pub const WALL: bool = cfg!(feature = "workshop");

/// The devices not ready for everyone.
const UNFINISHED: [&str; 2] = [POP_ID, WORKSHOP_ID];

/// Whether this build's choosers offer the built-in device `id`.
pub fn offered(id: &str) -> bool {
    offered_in(SHOWN, id)
}

pub fn offered_in(workshop: bool, id: &str) -> bool {
    workshop || !UNFINISHED.contains(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_without_the_feature_offers_tg_plate_but_not_the_unfinished_ones() {
        let left: Vec<&str> = soundcraft_dsp::plugins().iter().map(|p| p.id).filter(|id| !offered_in(false, id)).collect();
        assert_eq!(left, UNFINISHED, "they exist, and nothing else is held back");
        assert!(offered_in(true, POP_ID) && offered(WORKSHOP_ID));
    }
}
