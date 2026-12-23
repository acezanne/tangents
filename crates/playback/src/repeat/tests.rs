use super::*;

/// 1/16 and 1/8 of bars of 3840 ticks, on four bars.
const SIXTEENTHS: RepeatGrid = RepeatGrid { n: 64, cycle: 15_360 };
const EIGHTHS: RepeatGrid = RepeatGrid { n: 32, cycle: 15_360 };
const TRIPLETS: RepeatGrid = RepeatGrid { n: 96, cycle: 15_360 };

/// A session at 120 bpm and 48 kHz: a sixteenth is 6000 frames.
fn session() -> Session {
    let s = Session::default();
    assert_eq!(s.tempo.tick_to_samples(960, s.sample_rate), 24_000);
    s
}

struct Rig {
    keys: RepeatKeys,
    r: Repeater,
    s: Session,
    pos: i64,
    playing: bool,
    /// (frame since the rig began, on, pitch, velocity)
    out: Vec<(i64, bool, u8, u8)>,
    ran: i64,
}

impl Rig {
    fn new(pos: i64, playing: bool) -> Rig {
        Rig { keys: RepeatKeys::default(), r: Repeater::default(), s: session(), pos, playing, out: Vec::new(), ran: 0 }
    }

    fn run(&mut self, mut frames: i64, block: i64) {
        while frames > 0 {
            let n = block.min(frames);
            let mut out = Vec::with_capacity(64);
            self.r.block(&self.keys, &self.s, Block { pos: self.pos, frames: n, playing: self.playing }, &mut out);
            assert!(out.windows(2).all(|w| w[0].offset <= w[1].offset), "in time order");
            for e in out {
                assert!(i64::from(e.offset) < n);
                self.out.push((self.ran + i64::from(e.offset), e.status & 0xF0 == 0x90, e.data1, e.data2));
            }
            self.ran += n;
            if self.playing {
                self.pos += n;
            }
            frames -= n;
        }
    }

    fn ons(&self) -> Vec<i64> {
        self.out.iter().filter(|e| e.1).map(|e| e.0).collect()
    }

    /// Every note struck is let go before it is struck again, and none is left sounding.
    fn none_hangs(&self) {
        let mut down = std::collections::HashSet::new();
        for (at, on, pitch, _) in &self.out {
            if *on {
                assert!(down.insert(*pitch), "{pitch} struck twice at {at}");
            } else {
                down.remove(pitch);
            }
        }
        assert!(down.is_empty(), "{down:?} hang");
    }
}

#[test]
fn running_the_first_strike_waits_for_the_next_line_to_the_sample() {
    for block in [512, 480, 37] {
        let mut r = Rig::new(1000, true);
        r.keys.set_grid(Some(SIXTEENTHS));
        r.keys.hold(3, 2, 60, 90, false);
        r.run(20_000, block);
        assert_eq!(
            r.out,
            [(5000, true, 60, 90), (8000, false, 60, 0), (11_000, true, 60, 90), (14_000, false, 60, 0), (17_000, true, 60, 90)],
            "blocks of {block}"
        );
        r.keys.let_go(2, 60);
        r.run(20_000, block);
        assert_eq!(r.ons().len(), 3);
        r.none_hangs();
    }
}

#[test]
fn another_grid_takes_over_at_its_next_line() {
    let mut r = Rig::new(0, true);
    r.keys.set_grid(Some(SIXTEENTHS));
    r.keys.hold(0, 0, 60, 100, false);
    r.run(7000, 256);
    r.keys.set_grid(Some(EIGHTHS));
    r.run(19_000, 256);
    r.keys.set_grid(Some(TRIPLETS));
    r.run(11_000, 256);
    assert_eq!(r.ons(), [0, 6000, 12_000, 24_000, 28_000, 32_000, 36_000]);
}

#[test]
fn stopped_it_starts_at_once_and_later_keys_join_the_same_lines() {
    let mut r = Rig::new(1234, false);
    r.keys.set_grid(Some(SIXTEENTHS));
    r.run(700, 100);
    assert!(r.out.is_empty());
    r.keys.hold(0, 0, 60, 100, false);
    r.run(1300, 100);
    r.keys.hold(0, 0, 64, 100, false);
    r.run(5000, 100);
    assert_eq!(r.out.iter().filter(|e| e.1).map(|e| (e.0, e.2)).collect::<Vec<_>>(), [(700, 60), (6700, 60), (6700, 64)]);
    // All let go and pressed anew: at once again.
    r.keys.let_go(0, 60);
    r.keys.let_go(0, 64);
    r.run(1000, 100);
    r.keys.hold(0, 0, 65, 100, false);
    r.run(100, 100);
    assert_eq!(r.ons().last(), Some(&8000));
    r.keys.let_go(0, 65);
    r.run(100, 100);
    r.none_hangs();
}

#[test]
fn a_note_already_sounding_ends_at_the_first_strike_and_a_new_velocity_is_taken() {
    let mut r = Rig::new(3000, true);
    r.keys.set_grid(Some(SIXTEENTHS));
    r.keys.hold(0, 0, 60, 100, true);
    r.run(3500, 512);
    r.keys.hold(0, 0, 60, 50, false);
    r.run(6000, 512);
    assert_eq!(r.out, [(3000, false, 60, 0), (3000, true, 60, 100), (6000, false, 60, 0), (9000, true, 60, 50)]);
}

#[test]
fn no_grid_and_a_key_pressed_again_leave_nothing_sounding() {
    let mut r = Rig::new(0, true);
    r.keys.set_grid(Some(SIXTEENTHS));
    r.keys.hold(0, 0, 60, 100, false);
    r.run(100, 100);
    // Let go and pressed again within one block.
    r.keys.let_go(0, 60);
    r.keys.hold(0, 0, 60, 100, false);
    r.run(100, 100);
    assert_eq!(r.out, [(0, true, 60, 100), (100, false, 60, 0)]);
    r.run(6000, 100);
    r.keys.let_go(0, 60);
    r.keys.set_grid(None);
    r.run(20_000, 100);
    assert_eq!(r.ons(), [0, 6000]);
    r.none_hangs();
}

#[test]
fn a_key_held_through_a_stop_is_silent_until_it_is_held_anew() {
    let mut r = Rig::new(0, true);
    r.keys.set_grid(Some(SIXTEENTHS));
    r.keys.hold(0, 0, 60, 100, false);
    r.run(1000, 100);
    r.playing = false;
    r.run(20_000, 100);
    assert_eq!(r.ons(), [0]);
    r.none_hangs();
    r.keys.let_go(0, 60);
    r.keys.hold(0, 0, 60, 100, false);
    r.run(100, 100);
    assert_eq!(r.ons(), [0, 21_000]);
}

#[test]
fn a_full_block_ends_the_notes_in_the_next() {
    let mut r = Rig::new(0, true);
    r.keys.set_grid(Some(SIXTEENTHS));
    r.keys.hold(0, 0, 60, 100, false);
    r.run(100, 100);
    r.keys.let_go(0, 60);
    let mut full = Vec::with_capacity(1);
    full.push(LiveMidi { offset: 0, port: 0, status: 0xB0, data1: 1, data2: 1 });
    let room = full.capacity();
    full.resize(room, full[0]);
    r.r.block(&r.keys, &r.s, Block { pos: 100, frames: 100, playing: true }, &mut full);
    assert_eq!(full.len(), room, "it does not grow");
    r.run(100, 100);
    r.none_hangs();
}

#[test]
fn a_grid_that_cannot_be_is_none() {
    let k = RepeatKeys::default();
    k.set_grid(Some(RepeatGrid { n: 0, cycle: 10 }));
    assert_eq!(k.grid(), None);
    k.set_grid(Some(TRIPLETS));
    assert_eq!(k.grid(), Some(TRIPLETS));
    assert_eq!((TRIPLETS.at(1), TRIPLETS.at(96), TRIPLETS.at(-1)), (160, 15_360, -160));
}
