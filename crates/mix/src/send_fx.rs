//! tangents fork: tg-basics on the send path. A channel's first tg-basics insert holds a second
//! instance that processes only the copy of the channel's signal that feeds its sends (see
//! `soundcraft_dsp::plugins::basics::SendPath`); the channel's own signal never passes through
//! it. Its parameters are the insert's own `send.` parameters, so they are stored, automated,
//! modulated and mapped like any other of the insert's: [`crate::strip::apply_params`] sets them
//! per block (per matrix step while the matrix plays), with the channel instance's.
//!
//! The tap: after the channel fader (as sends are without it), or, with `send.pre`, before it at
//! `send.level`. While the send instance is at its defaults (and settled) and the tap is after the
//! fader, nothing here touches the strip: the sends read what they always did, bit for bit. Once
//! it has something to do, the feed is copied into the strip's pre-fader buffer (`Strip::pre`),
//! processed there and every send reads it (`Strip::send_fed`); it has no latency, so the
//! existing alignment of that buffer is all it needs.

use super::Mods;
use super::strip::{Strip, apply_params};
use soundcraft_dsp::SendPath;
use soundcraft_dsp::plugins::basics::BASICS_INFO;
use soundcraft_model::Track;
use soundcraft_time::Samples;

/// The send path of `t`'s first tg-basics, its parameters applied for the block at `pos` (an
/// insert bypassed on the channel still has its send side): its slot and state. None: no
/// tg-basics, an inactive or failed one, or no sends to feed.
pub(crate) fn path(t: &Track, strip: &mut Strip, pos: Samples, mods: Mods<'_>) -> Option<(usize, SendPath)> {
    t.mixer.sends.iter().flatten().next()?;
    for (i, ins) in t.mixer.inserts.iter().enumerate() {
        // (One on a drum track's chain b has none: the sends carry both chains, see `drum_chains`.)
        let Some(ins) = ins.as_ref().filter(|ins| ins.plugin == BASICS_INFO.id && !super::drum_chains::on_b(t, ins)) else { continue };
        let slot = strip.plugins.get_mut(i)?.as_mut()?;
        if !ins.active || slot.failed {
            return None;
        }
        // The channel's chain skipped it: its parameters were not applied this block.
        if ins.bypass {
            apply_params(slot, ins, t, i, pos, mods.slot(i));
        }
        return slot.plugin.send_path().map(|p| (i, p));
    }
    None
}

/// Whether the send path taps before the fader (the strip's pre-fader copy must be made).
pub(crate) fn taps_pre(path: Option<(usize, SendPath)>) -> bool {
    path.is_some_and(|(_, p)| p.pre)
}

/// After the fader: the sends' feed, when the send path does anything (else as it was). The
/// pre-fader copy is made already when it taps there.
pub(crate) fn feed(strip: &mut Strip, path: Option<(usize, SendPath)>, frames: usize) {
    let was = std::mem::replace(&mut strip.send_fed, false);
    strip.send_reading = None;
    let Some((i, p)) = path.filter(|(_, p)| p.pre || p.run) else {
        strip.send_gain = f32::NAN;
        return;
    };
    // What the delay line held from an earlier time is not this feed's.
    if !was {
        strip.align_pre.clear();
    }
    if p.pre {
        // The level, ramped over the block from the last one's (no zipper); a new tap starts at it.
        let from = if strip.send_gain.is_finite() { strip.send_gain } else { p.gain };
        let step = (p.gain - from) / frames.max(1) as f32;
        for c in strip.pre.iter_mut() {
            for (n, x) in c.iter_mut().take(frames).enumerate() {
                *x *= from + step * (n + 1) as f32;
            }
        }
        strip.send_gain = p.gain;
    } else {
        strip.pre.resize_with(strip.buf.len(), Vec::new);
        for (d, src) in strip.pre.iter_mut().zip(strip.buf.iter()) {
            d.clear();
            d.extend_from_slice(src.get(..frames).unwrap_or(&[]));
        }
        strip.send_gain = f32::NAN;
    }
    if p.run
        && let Some(Some(slot)) = strip.plugins.get_mut(i)
    {
        slot.plugin.process_send(&mut strip.pre, frames);
        // A send instance gone wrong is silenced for the block, as an insert would be.
        if !strip.pre.iter().all(|c| c.iter().take(frames).fold(true, |ok, x| ok & x.is_finite())) {
            strip.pre.iter_mut().for_each(|c| c.iter_mut().take(frames).for_each(|x| *x = 0.0));
        }
        strip.send_reading = slot.plugin.send_path().map(|p| p.reading);
    }
    strip.send_fed = true;
}
