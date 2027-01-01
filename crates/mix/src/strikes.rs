//! tangents fork: what strikes a contraption (tg-plate, tg-workshop) that is an insert.
//!
//! As an instrument it is played like any other. As an insert it has no notes of its own, so the
//! strip hands it some, as key hits ([`soundcraft_dsp::Plugin::key_on`]):
//! - with no `source` named, the notes its own track's instrument is played, when it is played
//!   them (whatever the clips, the live keys and a drum variation make of them): the instrument's
//!   tap writes each down here ([`Strikes::hear`]);
//! - with a `source`, that track's, scheduled a second time a little ahead as tg-duck's are (see
//!   [`super::duck`]); the insert keeps them until they are due;
//! - with the `source` [`MANUALLY`], nobody's: only the hand's knocks (below) strike it. (A knock kept
//!   and looped is a note of an instrument that names [`KNOCK`]: the device tells it itself.)
//!
//! Besides, whether it is an insert or an instrument, the notes of the tracks its [`KNOCKS`] name
//! strike it: knocks kept from the events lane, looped on silent tracks of their own. They are
//! scheduled as another track's are ([`knocks`]), but for their track's mute, which silences them.
//!
//! **The hand** (the 3D view's knocks) comes as control changes on the app's own port, addressed to
//! the track. An insert's are preceded by [`hand::DEVICE`] with its slot, and only that insert gets
//! them, so knocking on one contraption of a track leaves the others still.

use super::duck::{FEEDS, Feed, To};
use super::strip::{Block, LiveInput, PluginSlot};
use soundcraft_dsp::Plugin;
use soundcraft_dsp::plugins::contraption::{KNOCK, KNOCKS, MANUALLY, hand};
use soundcraft_model::{Session, Track};

// A kept knock is told by a variation a note can carry.
const _: () = assert!(KNOCK < super::MAX_VARIATIONS && MANUALLY > 0.0);

/// Notes written down in a block at most.
const HEARD: usize = 64;

/// A strip's: the notes its instrument was played this block, its contraptions' shadows of their
/// sources, and which device the hand is on. Allocated once, with the strip.
pub(crate) struct Strikes {
    own: Vec<(usize, u8, u8)>,
    feeds: [Feed; FEEDS],
    on: u8,
}

/// The shadows `plugin` needs of the tracks its knocks are on (none for all but a contraption).
pub(crate) fn feeds_for(plugin: &dyn Plugin) -> Vec<Feed> {
    let n = if plugin.wants_key() && plugin.param(KNOCKS[0]).is_some() { KNOCKS.len() } else { 0 };
    (0..n).map(|_| Feed::new()).collect()
}

/// Hands the device in `slot` of track `t` the kept knocks it is struck by in the block `blk` (call
/// after its parameters are set and before it processes).
pub(crate) fn knocks(s: &Session, t: &Track, slot: &mut PluginSlot, live: &LiveInput<'_>, blk: Block) {
    for (k, f) in slot.knocks.iter_mut().enumerate() {
        super::duck::follow(s, t, f, To::Knock(k), slot.plugin.as_mut(), live, blk);
    }
}

/// The hand on no insert.
const NOWHERE: u8 = u8::MAX;

impl Strikes {
    pub(crate) fn new() -> Strikes {
        Strikes { own: Vec::with_capacity(HEARD), feeds: [Feed::new(), Feed::new()], on: NOWHERE }
    }

    /// The instrument is played a note at `offset` of the block.
    pub(crate) fn hear(&mut self, offset: usize, note: u8, velocity: u8) {
        if self.own.len() < HEARD {
            self.own.push((offset, note, velocity));
        }
    }

    /// The block is over.
    pub(crate) fn done(&mut self) {
        self.own.clear();
    }

    /// Hands insert `i` of track `t` what strikes it in the block `blk` (call after its parameters
    /// are set and before it processes). `rank`: which of the strip's contraptions it is (the first
    /// [`FEEDS`] hear other tracks). `rows`, `on_b`: on a split drum track, the rows on chain b
    /// and whether the insert is on it: only the notes of its own chain strike it (see
    /// `drum_chains`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn feed(
        &mut self,
        s: &Session,
        t: &Track,
        (i, rank): (usize, usize),
        (rows, on_b): (u16, bool),
        slot: &mut PluginSlot,
        live: &LiveInput<'_>,
        blk: Block,
    ) {
        super::duck::feed(s, t, (i, rank, To::Key), slot, &mut self.feeds, live, blk);
        knocks(s, t, slot, live, blk);
        if slot.plugin.param("source").unwrap_or(0.0).round() < 1.0 {
            let device = t.instrument.as_ref().map_or("", |x| x.plugin.as_str());
            for &(offset, note, velocity) in self.own.iter().filter(|x| super::drum_chains::plays(device, rows, x.1) == on_b) {
                slot.plugin.key_on(offset.min(blk.frames.saturating_sub(1)), note, velocity);
            }
        }
        self.by_hand(t, i, slot, live, blk);
    }

    fn by_hand(&mut self, t: &Track, i: usize, slot: &mut PluginSlot, live: &LiveInput<'_>, blk: Block) {
        let Some(targets) = live.targets else { return };
        // (Each insert goes through the block's events from where the last block left the hand.)
        let mut on = self.on;
        for e in live.midi.iter().filter(|e| e.status & 0xF0 == 0xB0) {
            let (cc, value) = (e.data1 & 0x7F, e.data2 & 0x7F);
            let ours = live.ports.and_then(|p| p.name(e.port)) == Some(targets.port()) && targets.track(e.channel()) == Some(t.id);
            if !ours {
                continue;
            }
            if cc == hand::DEVICE {
                on = value;
            } else if usize::from(on) == i && (hand::X..=hand::ROLL).contains(&cc) {
                let at = usize::try_from(e.offset).unwrap_or(0).min(blk.frames.saturating_sub(1));
                slot.plugin.midi(at, [0xB0, cc, value]);
            }
        }
    }

    /// Where the hand is after the block's events.
    pub(crate) fn follow(&mut self, t: &Track, live: &LiveInput<'_>) {
        let Some(targets) = live.targets else { return };
        for e in live.midi.iter().filter(|e| e.status & 0xF0 == 0xB0 && e.data1 & 0x7F == hand::DEVICE) {
            if live.ports.and_then(|p| p.name(e.port)) == Some(targets.port()) && targets.track(e.channel()) == Some(t.id) {
                self.on = e.data2 & 0x7F;
            }
        }
    }
}
