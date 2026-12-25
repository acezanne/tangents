use super::clips::Key;
use super::live_midi::LiveNotes;
use super::strip::Strip;
use super::{ClipContent, CtrlKind, Range, SampleSource, Samples, Session, SourceAudio, TICKS_PER_QUARTER, Track};
use soundcraft_dsp::Plugin;
use std::sync::Arc;

/// The track's MIDI Track Offset (`midi.offset.<id>` in the edit values), in samples. Looked up
/// without formatting the key, since this runs on the audio thread every block.
fn midi_offset(s: &Session, t: &Track) -> i64 {
    const PREFIX: &str = "midi.offset.";
    s.edit
        .values
        .range::<str, _>((std::ops::Bound::Included(PREFIX), std::ops::Bound::Unbounded))
        .take_while(|(k, _)| k.starts_with(PREFIX))
        .find(|(k, _)| k.get(PREFIX.len()..).and_then(|id| id.parse::<u64>().ok()) == Some(t.id.0))
        .map(|(_, v)| *v)
        .filter(|v| v.is_finite())
        .map_or(0, |v| v as i64)
}

/// Send note on/offs and controllers for MIDI clips overlapping the block. With `chase` (the
/// first block after a start or seek), notes already sounding at `pos` are struck at the block
/// start too, so a chord that began before a seek is heard rather than skipped until the next one.
///
/// With `groove` (tangents fork, see `swing` and `warp`), note-ons and offs are played on swung
/// and warped time.
///
/// `live` holds the notes played live on the same instrument. Instruments end notes by pitch, so
/// a clip note-off is not sent while a live key holds that pitch: the key's own release ends it.
/// A note-off held back that way is told to `live`: when the key goes up earlier in the same
/// block, the note still lasts until the clip's note-off.
///
/// With `pitch` (tangents fork, see `pitch_maps`) a note sounds at the pitch the track's map
/// gives when it starts (the free clock at block start, `pitch.1`, places it against a change
/// that waits), and `sounding` remembers that pitch so its note-off ends what sounded. Notes
/// starting on a beat or lasting one or more are "strong" and read the strong map. Notes on
/// [`super::VERBATIM_CHANNEL`] are never re-pitched.
///
/// With `passes` (tangents fork, see `free_run`: the pass playing now and a pass's length in
/// ticks) a code pattern's notes play from that pass: those written `k` passes on play when
/// `k` is the pass, moved back to the first.
///
/// Notes starting before frame `from` of the block are not struck (tangents fork, see `stops`).
///
/// With an instrument that asks for it (tangents fork: tg-piano's `autotouch`, see `touch`), each
/// note plays as its reading has it at that amount: its velocity, a later onset and a changed
/// length, after the swing (the groove is the written time; the touch plays around it). Nothing
/// moves to or past `until` (a part window's end; the clip's end in any case).
///
/// A chord change's lead-in that moves held notes too (see `pitch_maps`): the block is played
/// in pieces cut at each moment they move, and there every clip note sounding (struck before it,
/// not ending there) whose pitch the maps now put elsewhere is struck again at the new pitch,
/// at the velocity it was struck with (its old pitch let go first).
///
/// `only` (tangents fork): all of the clips, or one of the two times of a clip with a part window
/// (see [`Only`]).
// The block, the instrument, its held and live notes, and whether this block chases: one call per
// block from `render_instrument`, so a struct would only repack these.
#[allow(clippy::too_many_arguments)]
pub(crate) fn schedule_notes(
    s: &Session,
    t: &Track,
    pos: Samples,
    frames: usize,
    inst: &mut dyn Plugin,
    (held, sounding): (&mut Vec<u8>, &mut Sounding),
    live: &mut LiveNotes,
    (chase, muted, groove, pitch, from): (bool, u128, super::Groove<'_>, Option<(super::PitchesAt<'_>, Option<Samples>)>, usize),
    passes: Option<(i64, i64)>,
    (floor, until, index, only): (Samples, Samples, Option<&super::NoteIndex>, Only),
    mods: super::Mods<'_>,
) {
    let led = pitch.and_then(|(m, c)| Some((m, c?))).filter(|(m, _)| m.held_lead(t.id));
    let Some((maps, clock)) = led else {
        return schedule_piece(s, t, pos, frames, inst, (held, sounding), live, (chase, muted, groove, pitch, from), passes, (floor, until, index, only), mods);
    };
    let end = clock.saturating_add(frames as i64);
    let offset = midi_offset(s, t);
    let (mut x, mut look) = (clock, clock);
    loop {
        let mark = maps.next_mark(t.id, look, end);
        let stop = mark.unwrap_or(end);
        if stop > x {
            let done = usize::try_from(x - clock).unwrap_or(0);
            let run = usize::try_from(stop - x).unwrap_or(0);
            let mut shifted = Shifted { inner: &mut *inst, shift: done };
            let piece = (chase && done == 0, muted, groove, Some((maps, Some(x))), from.saturating_sub(done));
            schedule_piece(s, t, pos.saturating_add(done as i64), run, &mut shifted, (&mut *held, &mut *sounding), &mut *live, piece, passes, (floor, until, index, only), mods);
            x = stop;
        }
        let Some(m) = mark else { break };
        let at = usize::try_from(m - clock).unwrap_or(0);
        let here = pos.saturating_sub(offset).saturating_add(at as i64);
        sounding.restrike(here, |w, strong, start| maps.sound(t.id, (w, Some(start)), strong, Some(m)), |old, new, vel| {
            if let Some(p) = old {
                held.retain(|h| *h != p);
                if !live.holds(p) {
                    inst.note_off(at, p);
                }
            }
            inst.note_on(at, new, vel);
            if !held.contains(&new) && held.len() < 128 {
                held.push(new);
            }
        });
        look = m.saturating_add(1);
    }
}

/// A piece of a block, as [`schedule_notes`] plays it.
#[allow(clippy::too_many_arguments)]
fn schedule_piece(
    s: &Session,
    t: &Track,
    pos: Samples,
    frames: usize,
    inst: &mut dyn Plugin,
    (held, sounding): (&mut Vec<u8>, &mut Sounding),
    live: &mut LiveNotes,
    (chase, muted, groove, pitch, from): (bool, u128, super::Groove<'_>, Option<(super::PitchesAt<'_>, Option<Samples>)>, usize),
    passes: Option<(i64, i64)>,
    (floor, until, index, only): (Samples, Samples, Option<&super::NoteIndex>, Only),
    mods: super::Mods<'_>,
) {
    let sr = s.sample_rate;
    let touch = touch_amount(inst);
    // MIDI Track Offsets: the track's notes sound `offset` samples later (earlier if negative), so
    // the block looks that far back into the clips.
    let offset = midi_offset(s, t);
    let pos = pos.saturating_sub(offset);
    let end = pos.saturating_add(frames as i64);
    // Notes start from frame `from` of the block on (tangents fork: a track coming in on the bar).
    let first = pos.saturating_add(from as i64);
    let mut range: Option<f32> = None;
    for clip in t.clips() {
        if clip.muted {
            continue;
        }
        let ClipContent::Midi { sequence } = &clip.content else { continue };
        // A note-off clamped to the clip end falls on the first sample after the
        // clip, so a block starting exactly there still releases its notes.
        if !clip.range().overlaps(&Range { start: pos, end }) && clip.end() != pos {
            continue;
        }
        let base = s.tempo.samples_to_ticks(clip.start, sr);
        // Canvas slides first (tangents fork, see `slides`): a note struck where one begins
        // starts on it. Not moved by the real-time properties (they belong to the curve).
        for c in sequence.ctrls.iter().filter(|c| c.tick >= 0 && only != Only::Window) {
            let Some(cents) = super::slides::slide_cents(c) else { continue };
            // (With the note, where the track is warped.)
            let tick = base.saturating_add(c.tick);
            let at = match groove.warp {
                Some(_) => samples_at(s, super::Groove { swing: 0.0, ..groove }.onset(None, tick as f64)),
                None => s.tempo.tick_to_samples(tick, sr),
            };
            if at >= first && at < end && at < clip.end() {
                let r = *range.get_or_insert_with(|| super::slides::bend_range(s, t, Some(mods)));
                super::slides::deliver(inst, usize::try_from(at - pos).unwrap_or(0), cents as f32 / 100.0, r);
            }
        }
        // MIDI Real-Time Properties (non-destructive velocity/transpose/duration/delay).
        let rtp = |name: &str, d: f64| Key::new(format_args!("rtp.{}.{name}", t.id.0)).map_or(d, |k| s.edit.value(k.as_str(), d));
        let (dv, dp, dur, delay) = if s.edit.values.is_empty() {
            (0i64, 0i64, 1.0f64, 0i64)
        } else {
            (
                rtp("velocity", 0.0).clamp(-127.0, 127.0) as i64,
                rtp("transpose", 0.0).clamp(-127.0, 127.0) as i64,
                rtp("duration", 100.0).clamp(1.0, 1000.0) / 100.0,
                rtp("delay", 0.0).clamp(-1e7, 1e7) as i64,
            )
        };
        // The block in clip ticks, one tick wider on each side so rounding never drops an event
        // (and before it as far as swing can delay a note).
        // (And, with the touch, as far back as a note-off can be held on.)
        // (And the time warp, either way.)
        let warp = groove.warp.map_or(0, |w| w.reach());
        let early = warp + if groove.swing > 0.0 { TICKS_PER_QUARTER / 8 } else { 0 };
        let reach = touch.map_or(0, |_| (TOUCH_REACH_S * sr.as_f64()) as i64);
        // Manual offsets (tangents fork, see `timing`): as far either way as one can move a note.
        let nudged = super::timing::has_nudges(s, clip.id);
        let nudge = if nudged { (super::timing::MAX_MS / 1000.0 * sr.as_f64()).ceil() as i64 } else { 0 };
        let near = s.tempo.samples_to_ticks(pos.saturating_sub(reach + nudge), sr).saturating_sub(base).saturating_sub(1 + early)
            ..=s.tempo.samples_to_ticks(end.saturating_add(nudge), sr).saturating_sub(base).saturating_add(1 + warp);
        let ctx = super::timing::Ctx {
            s,
            clip,
            notes: &sequence.notes,
            swing: groove.swing,
            warp: groove.warp,
            touch: touch.map(|a| (a, t.id.0)),
            floor,
            until,
            nudged,
        };
        // Of a dense clip only the notes around the block (tangents fork, see `note_index`).
        let patterned = passes.is_some_and(|(_, ticks)| ticks > 0);
        let around = index.map_or(0..sequence.notes.len(), |i| i.around(&sequence.notes, &near, (delay, dur > 1.0, patterned)));
        let skipped = around.start;
        for (idx, n0) in sequence.notes.get(around).unwrap_or(&[]).iter().enumerate() {
            let idx = idx + skipped;
            if !only.takes(n0.channel) {
                continue;
            }
            let mut n = *n0;
            n.velocity = (i64::from(n.velocity) + dv).clamp(1, 127) as u8;
            n.pitch = (i64::from(n.pitch) + dp).clamp(0, 127) as u8;
            n.length = ((n.length as f64 * dur) as i64).max(1);
            if let Some((k, ticks)) = passes.filter(|(_, t)| *t > 0)
                && super::PATTERN_CHANNELS.contains(&n0.channel)
            {
                let q = n0.start.div_euclid(ticks);
                if q != k {
                    continue;
                }
                n.start -= q * ticks;
            }
            n.start = n.start.saturating_add(delay).max(0);
            // A note whose on and off both fall outside the block sends nothing: skip it before
            // converting its positions, so a long sequence costs a comparison per note per block.
            if n.start > *near.end() || n.start.saturating_add(n.length) < *near.start() {
                continue;
            }
            let on_tick = base.saturating_add(n.start);
            // Swing, the touch, a manual offset: where the note sounds (see `timing`).
            let placed = super::timing::place(&ctx, idx, &n, |on, off| on < end && off.saturating_add(reach) >= pos);
            let (on, velocity) = (placed.on, placed.velocity);
            let off = placed.off.min(clip.end());
            if on >= clip.end() {
                continue;
            }
            if ((on >= first && on < end) || (chase && on < pos && off > pos)) && !super::NoteMutes::muted(muted, n0.pitch) {
                let at = usize::try_from(on - pos).unwrap_or(0);
                let (p, gain) = pitch.filter(|_| n0.channel != super::VERBATIM_CHANNEL).map_or((n.pitch, super::FULL_GAIN), |(maps, clock)| {
                    let strong = on_tick.rem_euclid(TICKS_PER_QUARTER) == 0 || n.length >= TICKS_PER_QUARTER;
                    maps.sound(t.id, (n.pitch, Some(n0.start)), strong, clock.map(|c| c.saturating_add(at as i64)))
                });
                sounding.on(n.pitch, p);
                // (A window's notes end in its own time: no end a loop wrap could act on.)
                if only != Only::Window {
                    sounding.ends_at(n.pitch, off);
                }
                // A drum hit's sound variation rides on its release velocity (see `variation_of`).
                // A row's velocity the modulation matrix scales (tangents fork, see `modulation`).
                let vel = mods.velocity(n0.pitch, velocity);
                if pitch.is_some() {
                    let strong = on_tick.rem_euclid(TICKS_PER_QUARTER) == 0 || n.length >= TICKS_PER_QUARTER;
                    sounding.struck(n.pitch, vel, strong, n0.start);
                }
                inst.note_on_variant(at, p, super::gained(vel, gain), super::variation_of(n0.release_velocity));
                if !held.contains(&p) && held.len() < 128 {
                    held.push(p);
                }
            }
            if off >= pos && off < end {
                let at = usize::try_from(off - pos).unwrap_or(0);
                if let Some(p) = sounding.off(n.pitch) {
                    if live.holds(p) {
                        live.clip_off_held_back(p, at);
                    } else {
                        inst.note_off(at, p);
                    }
                    held.retain(|h| *h != p);
                }
            }
        }
        // Events before tick 0 are what a start trim hid: they don't play.
        for c in sequence.ctrls.iter().filter(|c| c.tick >= 0 && only != Only::Timeline && super::slides::slide_cents(c).is_none()) {
            let tick = c.tick.saturating_add(delay).max(0);
            if !near.contains(&tick) {
                continue;
            }
            let at = s.tempo.tick_to_samples(base.saturating_add(tick), sr);
            if at >= pos && at < end && at < clip.end() {
                inst.midi(usize::try_from(at - pos).unwrap_or(0), ctrl_message(c.kind, c.value, dp));
            }
        }
    }
}

/// How far (s) the touch can hold a note-off past its written place: the block looks that far
/// back for note-offs.
const TOUCH_REACH_S: f64 = 0.25;

/// The touch's amount the instrument asks for (tangents fork: tg-piano's `autotouch`, percent),
/// none at 0 or for any other instrument.
fn touch_amount(inst: &dyn Plugin) -> Option<f64> {
    use soundcraft_dsp::plugins::piano::{AUTOTOUCH, PIANO_ID};
    if inst.info().id != PIANO_ID {
        return None;
    }
    inst.param(AUTOTOUCH).map(|p| f64::from(p) / 100.0).filter(|a| a.is_finite() && *a > 0.0)
}

/// The pitch each written clip note sounds at while it lasts (tangents fork: the chord field
/// re-pitches notes), and how many notes sound at each pitch: two written notes can land on one
/// pitch, which is let go when the last of them ends.
#[derive(Clone)]
pub(crate) struct Sounding {
    of: [u8; 128],
    count: [u8; 128],
    /// When each written clip note ends (its note-off's timeline sample), for a loop wrap
    /// (tangents fork); [`NO_END`] for notes struck otherwise (a drum variation ends its own).
    until: [Samples; 128],
    /// The velocity each written clip note was struck with and whether it is strong (tangents
    /// fork: a lead-in strikes held notes again, see [`schedule_notes`]); 0: not known.
    vel: [u8; 128],
    strong: u128,
    /// Where each was written (its clip tick, see `pitch_maps::NoteSounds`).
    start: [i64; 128],
}

const SILENT: u8 = u8::MAX;
const NO_END: Samples = Samples::MIN;

impl Default for Sounding {
    fn default() -> Sounding {
        Sounding { of: [SILENT; 128], count: [0; 128], until: [NO_END; 128], vel: [0; 128], strong: 0, start: [0; 128] }
    }
}

impl Sounding {
    /// Written `w` starts, sounding at `p`. A written pitch struck again while it sounds moves
    /// to the new pitch (the old one is counted out).
    pub(crate) fn on(&mut self, w: u8, p: u8) {
        let (w, p) = (usize::from(w & 0x7F), p & 0x7F);
        self.until[w] = NO_END;
        self.vel[w] = 0;
        if let Some(&old) = self.of.get(w).filter(|o| **o != SILENT) {
            let c = &mut self.count[usize::from(old)];
            *c = c.saturating_sub(1);
        }
        self.of[w] = p;
        let c = &mut self.count[usize::from(p)];
        *c = c.saturating_add(1);
    }

    /// Written `w` ends: the pitch to send its note-off at, none while another note still sounds
    /// there. A note whose start was not played (muted, or before the block) ends at its written
    /// pitch, unless a re-pitched note sounds there.
    pub(crate) fn off(&mut self, w: u8) -> Option<u8> {
        let wi = usize::from(w & 0x7F);
        self.until[wi] = NO_END;
        self.vel[wi] = 0;
        let p = std::mem::replace(&mut self.of[wi], SILENT);
        if p == SILENT {
            return (self.count[wi] == 0).then_some(w & 0x7F);
        }
        let c = &mut self.count[usize::from(p)];
        *c = c.saturating_sub(1);
        (*c == 0).then_some(p)
    }

    /// Nothing sounds (a stop or seek).
    pub(crate) fn clear(&mut self) {
        *self = Sounding::default();
    }

    /// Written clip note `w` (struck just now) at velocity `vel`, strong or not, written at clip
    /// tick `start`.
    pub(crate) fn struck(&mut self, w: u8, vel: u8, strong: bool, start: i64) {
        let w = usize::from(w & 0x7F);
        self.start[w] = start;
        self.vel[w] = vel.max(1);
        if strong {
            self.strong |= 1 << w;
        } else {
            self.strong &= !(1 << w);
        }
    }

    /// Every clip note sounding at timeline sample `here` (struck with a known velocity, not
    /// ending there) that `to` (written pitch, strong, written tick: pitch and gain) now puts elsewhere moves there: `strike`
    /// gets the pitch to let go (none while another note still sounds there), the new one and
    /// the velocity.
    pub(crate) fn restrike(&mut self, here: Samples, to: impl Fn(u8, bool, i64) -> (u8, u16), mut strike: impl FnMut(Option<u8>, u8, u8)) {
        for w in 0..128usize {
            let (p, vel, until) = (self.of[w], self.vel[w], self.until[w]);
            if p == SILENT || vel == 0 || (until != NO_END && until <= here) {
                continue;
            }
            let (q, gain) = to(w as u8, self.strong & (1 << w) != 0, self.start[w]);
            let q = q & 0x7F;
            if q == p {
                continue;
            }
            let c = &mut self.count[usize::from(p)];
            *c = c.saturating_sub(1);
            let old = (*c == 0).then_some(p);
            self.of[w] = q;
            let c = &mut self.count[usize::from(q)];
            *c = c.saturating_add(1);
            strike(old, q, super::gained(vel, gain));
        }
    }

    /// Written clip note `w` (struck just now) ends at timeline sample `off`.
    pub(crate) fn ends_at(&mut self, w: u8, off: Samples) {
        self.until[usize::from(w & 0x7F)] = off;
    }

    /// A part window ends (tangents fork): its notes, those with no known end, are counted out;
    /// the ones on the timeline sound on (see [`Only`]).
    fn end_window(&mut self) {
        for w in 0..128 {
            let p = self.of[w];
            if p == SILENT || self.until[w] != NO_END {
                continue;
            }
            self.of[w] = SILENT;
            self.vel[w] = 0;
            let c = &mut self.count[usize::from(p)];
            *c = c.saturating_sub(1);
        }
    }

    /// Whether something sounds at pitch `p`.
    pub(crate) fn sounds(&self, p: u8) -> bool {
        self.count[usize::from(p & 0x7F)] > 0
    }

    /// The loop wraps at timeline sample `end` (tangents fork): every clip note still sounding is
    /// counted out and handed to `carry` with how long it has left past `end` (0: it ended right
    /// there, its note-off never reached) and the pitch it sounds at, so it can sound on for
    /// that long into the next pass instead of being cut.
    pub(crate) fn wrap(&mut self, end: Samples, mut carry: impl FnMut(Samples, u8)) {
        for w in 0..128 {
            let (p, until) = (self.of[w], self.until[w]);
            if p == SILENT || until == NO_END {
                continue;
            }
            self.of[w] = SILENT;
            self.until[w] = NO_END;
            self.vel[w] = 0;
            let c = &mut self.count[usize::from(p)];
            *c = c.saturating_sub(1);
            if *c == 0 {
                carry(until.saturating_sub(end).max(0), p);
            }
        }
    }
}

/// Where timeline tick `tick` sounds with swing `amount`, in samples (between whole ticks by
/// linear interpolation, so swing does not round to the tick grid).
pub(crate) fn swung_samples(s: &Session, tick: i64, amount: f64) -> Samples {
    samples_at(s, super::swung_tick(tick as f64, amount))
}

/// Timeline tick `t` (between whole ones too) in samples.
pub(crate) fn samples_at(s: &Session, t: f64) -> Samples {
    let whole = t.floor();
    let a = s.tempo.tick_to_samples(whole as i64, s.sample_rate);
    let frac = t - whole;
    if frac <= 0.0 {
        return a;
    }
    let b = s.tempo.tick_to_samples(whole as i64 + 1, s.sample_rate);
    a + ((b - a) as f64 * frac).round() as i64
}

/// A controller event as a MIDI 1.0 message on channel 1 (where the notes go), with `transpose`
/// applied to a poly-pressure key.
fn ctrl_message(kind: CtrlKind, value: i32, transpose: i64) -> [u8; 3] {
    let v7 = value.clamp(0, 127) as u8;
    match kind {
        CtrlKind::Cc(n) => [0xB0, n & 0x7F, v7],
        CtrlKind::PitchBend => {
            let v = value.saturating_add(8192).clamp(0, 16383);
            [0xE0, (v & 0x7F) as u8, (v >> 7) as u8]
        }
        CtrlKind::ChannelPressure => [0xD0, v7, 0],
        CtrlKind::PolyPressure(k) => [0xA0, (i64::from(k) + transpose).clamp(0, 127) as u8, v7],
        CtrlKind::Program => [0xC0, v7, 0],
    }
}

/// Before an instrument plays from `pos`: reset its controllers, then send each one the last value
/// it had on this track before `pos`. Returns the control changes that were given a value, bit
/// `n` for CC `n`.
pub(crate) fn chase_controllers(s: &Session, t: &Track, pos: Samples, inst: &mut dyn Plugin) -> u128 {
    inst.midi(0, [0xB0, 121, 0]);
    let pos = pos.saturating_sub(midi_offset(s, t));
    const BEND: usize = 128;
    const PRESSURE: usize = 129;
    const PROGRAM: usize = 130;
    // tangents fork: a canvas slide (see `slides`), apart from the wheel.
    const SLIDE: usize = 131;
    // MIDI Real-Time Properties: the delay moves the track's controllers as it does when they
    // are played (`schedule_notes`), so a value is in the past here when it was already sent.
    let delay = if s.edit.values.is_empty() {
        0i64
    } else {
        Key::new(format_args!("rtp.{}.delay", t.id.0)).map_or(0.0, |k| s.edit.value(k.as_str(), 0.0)).clamp(-1e7, 1e7) as i64
    };
    let mut last = [(i64::MIN, 0i32); 132];
    let mut sent = 0u128;
    let sr = s.sample_rate;
    for clip in t.clips() {
        let ClipContent::Midi { sequence } = &clip.content else { continue };
        if clip.muted || clip.start >= pos {
            continue;
        }
        let base = s.tempo.samples_to_ticks(clip.start, sr);
        let until = pos.min(clip.end());
        for c in sequence.ctrls.iter().filter(|c| c.tick >= 0) {
            if let Some(cents) = super::slides::slide_cents(c) {
                let at = s.tempo.tick_to_samples(base.saturating_add(c.tick), sr);
                if at < until
                    && let Some(l) = last.get_mut(SLIDE)
                    && at >= l.0
                {
                    *l = (at, cents);
                }
                continue;
            }
            let slot = match c.kind {
                CtrlKind::Cc(n) => usize::from(n & 0x7F),
                CtrlKind::PitchBend => BEND,
                CtrlKind::ChannelPressure => PRESSURE,
                CtrlKind::Program => PROGRAM,
                CtrlKind::PolyPressure(_) => continue,
            };
            let at = s.tempo.tick_to_samples(base.saturating_add(c.tick.saturating_add(delay).max(0)), sr);
            if at < until
                && let Some(l) = last.get_mut(slot)
                && at >= l.0
            {
                *l = (at, c.value);
            }
        }
    }
    for (slot, &(at, value)) in last.iter().enumerate() {
        if slot == SLIDE {
            if at != i64::MIN {
                super::slides::deliver(inst, 0, value as f32 / 100.0, super::slides::bend_range(s, t, None));
            }
            continue;
        }
        let kind = match slot {
            BEND => CtrlKind::PitchBend,
            PRESSURE => CtrlKind::ChannelPressure,
            PROGRAM => CtrlKind::Program,
            n => CtrlKind::Cc(u8::try_from(n).unwrap_or(0)),
        };
        if at != i64::MIN {
            inst.midi(0, ctrl_message(kind, value, 0));
            if slot < 128 {
                sent |= 1u128 << slot;
            }
        }
    }
    sent
}

/// Session audio shared with a sample-playing instrument.
struct PoolSample(Arc<SourceAudio>);

impl SampleSource for PoolSample {
    fn sample_rate(&self) -> f32 {
        self.0.buffer.sample_rate as f32
    }
    fn num_channels(&self) -> usize {
        self.0.buffer.channels.len()
    }
    fn channel(&self, ch: usize) -> Option<&[f32]> {
        self.0.channel(ch)
    }
}

/// Hands a strip's instrument the audio of its insert's sample source when it changed (a new
/// sample, a cleared one, or a new instance). Missing media plays nothing.
pub(crate) fn sync_sample(strip: &mut Strip, want: Option<&soundcraft_model::Insert>, s: &Session) {
    let audio = want.and_then(|i| i.sample).and_then(|id| s.pool.get(id));
    let same = match (strip.sample.as_ref(), audio) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if same {
        return;
    }
    if let Some(inst) = strip.instrument.as_mut() {
        let shared = audio.map(|a| Arc::new(PoolSample(Arc::clone(a))) as Arc<dyn SampleSource>);
        inst.plugin.set_sample(shared);
    }
    strip.sample = audio.cloned();
}

/// Hands everything to `inner` `shift` frames later (tangents fork: a piece of the block).
struct Shifted<'a> {
    inner: &'a mut dyn Plugin,
    shift: usize,
}

impl Plugin for Shifted<'_> {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, _sample_rate: f32, _max_block: usize, _channels: usize) {}
    fn reset(&mut self) {}
    fn set_param(&mut self, id: &str, value: f32) -> bool {
        self.inner.set_param(id, value)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, _io: &mut [Vec<f32>], _frames: usize) {}
    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.inner.note_on(offset.saturating_add(self.shift), note, velocity);
    }
    fn note_on_variant(&mut self, offset: usize, note: u8, velocity: u8, variant: u8) {
        self.inner.note_on_variant(offset.saturating_add(self.shift), note, velocity, variant);
    }
    fn note_off(&mut self, offset: usize, note: u8) {
        self.inner.note_off(offset.saturating_add(self.shift), note);
    }
    fn midi(&mut self, offset: usize, msg: [u8; 3]) {
        self.inner.midi(offset.saturating_add(self.shift), msg);
    }
    fn slide(&mut self, offset: usize, semitones: f32) -> bool {
        self.inner.slide(offset.saturating_add(self.shift), semitones)
    }
    fn all_notes_off(&mut self) {
        self.inner.all_notes_off();
    }
}

/// A part window's block (tangents fork, see `free_run`): from the free clock while it plays through, else
/// from the timeline position `pos`, in the pieces where the window plays without a jump, each scheduled as
/// the transport there would; where the window ends, every clip note still sounding gets its
/// note-off (a pitch a live key holds is left to the key). Notes keep no end a loop wrap would
/// act on: they end by their own note-offs, in the window's time.
// The same block state as `schedule_notes`, one call per block from `render_instrument`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn schedule_part(
    s: &Session,
    t: &Track,
    (pos, free_clock, frames): (Samples, Option<Samples>, usize),
    w: super::PartWindow,
    inst: &mut dyn Plugin,
    (held, sounding): (&mut Vec<u8>, &mut Sounding),
    live: &mut LiveNotes,
    (chase, muted, groove, pitch, from): (bool, u128, super::Groove<'_>, Option<(super::PitchesAt<'_>, Option<Samples>)>, usize),
    (mods, index): (super::Mods<'_>, Option<&super::NoteIndex>),
) {
    // Playing through, on the free clock (offline, none: the timeline).
    let clock = if w.free { free_clock.unwrap_or(pos) } else { pos };
    let sr = s.sample_rate;
    let start = s.tempo.tick_to_samples(w.from, sr);
    let len = s.tempo.tick_to_samples(w.from.saturating_add(w.len), sr).saturating_sub(start);
    let anchor = s.tempo.tick_to_samples(w.anchor, sr);
    if len <= 0 {
        return;
    }
    let mut done = 0usize;
    while done < frames {
        let rel = clock.saturating_add(done as i64).saturating_sub(anchor).rem_euclid(len);
        let run = usize::try_from(len - rel).unwrap_or(frames).min(frames - done).max(1);
        let mut shifted = Shifted { inner: &mut *inst, shift: done };
        let pitch = pitch.map(|(m, c)| (m, c.map(|c| c.saturating_add(done as i64))));
        let first = from.saturating_sub(done);
        schedule_notes(
            s,
            t,
            start.saturating_add(rel),
            run,
            &mut shifted,
            (&mut *held, &mut *sounding),
            &mut *live,
            (chase && done == 0, muted, groove, pitch, first),
            None,
            (start, start.saturating_add(len), index, Only::Window),
            mods,
        );
        done += run;
        if rel.saturating_add(run as i64) >= len {
            // The window's end: what sounds ends here (the next piece starts it over).
            let at = done.min(frames.saturating_sub(1));
            sounding.end_window();
            held.retain(|p| {
                if sounding.sounds(*p) {
                    return true;
                }
                if live.holds(*p) {
                    live.clip_off_held_back(*p, at);
                } else {
                    inst.note_off(at, *p);
                }
                false
            });
        }
    }
    // Notes sent here by canvas shapes play where the arrangement has them, whatever the window.
    let whole = (Samples::MIN, Samples::MAX, index, Only::Timeline);
    schedule_notes(s, t, pos, frames, inst, (held, sounding), live, (chase, muted, groove, pitch, from), None, whole, mods);
}

/// Which of a clip's notes a call plays (tangents fork). A clip with a part window (see
/// `free_run`) holds notes of two times: the part's own, played by its window, and the generated
/// ones ([`super::PATTERN_CHANNELS`]: a canvas shape sends its notes to the track) with the
/// slides, written where the arrangement has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Only {
    /// Every note, on the timeline (a clip without a window).
    All,
    /// The part's own notes and controllers.
    Window,
    /// The generated notes and the slides.
    Timeline,
}

impl Only {
    fn takes(self, channel: u8) -> bool {
        match self {
            Only::All => true,
            Only::Window => !super::PATTERN_CHANNELS.contains(&channel),
            Only::Timeline => super::PATTERN_CHANNELS.contains(&channel),
        }
    }
}
