//! tg-match's analyses as they run on a thread of their own (see `super`): a reference file, a
//! mixdown's capture, and a stretch of the project that was listened to. Each tells how far it is
//! (0 … 1) and is told whether to go on; none touches the project.

use soundcraft_dsp::plugins::matching::analysis::Analyser;
use soundcraft_dsp::plugins::matching::profile::Profile;
use soundcraft_engine::model::Insert;
use soundcraft_mix::mastering::{CHAIN_BLOCK, Chain};
use soundcraft_playback::mastered::{Mastered, Through};
use std::io::Read as _;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// What a cancelled analysis says.
pub const CANCELLED: &str = "analysis cancelled";

/// Frames of a decoded file analysed between two looks at the cancel switch.
const STEP: usize = 1 << 16;
/// The share of a reference's progress its reading and decoding have.
const DECODED: f32 = 0.4;
/// A capture file's header, bytes (see `soundcraft_playback::session_rec`).
const HEADER: usize = 44;

fn go_on(tell: &mut dyn FnMut(f32) -> bool, at: f32) -> Result<(), String> {
    if tell(at.clamp(0.0, 1.0)) { Ok(()) } else { Err(CANCELLED.into()) }
}

/// The whole audio file at `path` (whatever the app decodes, at its own sample rate; of more
/// than two channels the first two).
pub fn reference(path: &Path, tell: &mut dyn FnMut(f32) -> bool) -> Result<Profile, String> {
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    go_on(tell, 0.05)?;
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    let (_, buf) = craft_audio::decode(&bytes, ext.as_deref()).map_err(|e| format!("{name}: not audio we can read ({e})"))?;
    drop(bytes);
    go_on(tell, DECODED)?;
    let Some(left) = buf.channels.first().filter(|_| buf.sample_rate > 0) else { return Err(format!("{name}: no audio in it")) };
    let right = buf.channels.get(1).filter(|r| r.len() == left.len());
    let mut a = Analyser::new(buf.sample_rate as f32);
    let mut at = 0;
    while at < left.len() {
        let to = (at + STEP).min(left.len());
        match (left.get(at..to), right.and_then(|r| r.get(at..to))) {
            (Some(l), Some(r)) => a.feed(l, r),
            (Some(l), None) => a.feed_interleaved(l, 1),
            _ => {}
        }
        at = to;
        go_on(tell, DECODED + (1.0 - DECODED) * at as f32 / left.len() as f32)?;
    }
    a.finish().map_err(|e| format!("the reference is {e}"))
}

/// A mixdown's capture `master` as it sounds in front of tg-match: its pad (`pad_db`) undone,
/// through the chain's effects `before` it, main's fader not in it.
pub fn mixdown(master: &Path, pad_db: f32, rate: u32, bpm: f64, before: &[Insert], tell: &mut dyn FnMut(f32) -> bool) -> Result<Profile, String> {
    let chain = Chain::new(rate, bpm, before);
    let through = Through { pre: soundcraft_dsp::db_to_gain(-pad_db), post: 1.0, chain: Arc::new(Mutex::new(chain)) };
    let mut m = Mastered::open(master, 0, &through)?;
    let mut a = Analyser::new(m.rate() as f32);
    let total = m.total().max(1);
    let (mut buf, mut done) = (Vec::new(), 0u64);
    while m.next(&mut buf)? {
        a.feed_interleaved(&buf, 2);
        done += (buf.len() / 2) as u64;
        go_on(tell, done as f32 / total as f32)?;
    }
    a.finish().map_err(|e| format!("the mix is {e}"))
}

/// What was listened to: the float capture `file` (the main mix in front of its mastering
/// preview) through the mastering effects `before` tg-match.
pub fn heard(file: &Path, rate: u32, bpm: f64, before: &[Insert], tell: &mut dyn FnMut(f32) -> bool) -> Result<Profile, String> {
    let err = |e: std::io::Error| format!("what was heard: {e}");
    let total = std::fs::metadata(file).map_err(err)?.len().saturating_sub(HEADER as u64) / 8;
    let mut f = std::io::BufReader::new(std::fs::File::open(file).map_err(err)?);
    f.read_exact(&mut [0u8; HEADER]).map_err(err)?;
    let mut chain = Chain::new(rate, bpm, before);
    let mut a = Analyser::new(rate as f32);
    let (mut bytes, mut io) = (vec![0u8; CHAIN_BLOCK * 8], Vec::with_capacity(CHAIN_BLOCK * 2));
    let mut left = total;
    while left > 0 {
        let n = left.min(CHAIN_BLOCK as u64) as usize;
        let Some(part) = bytes.get_mut(..n * 8) else { break };
        f.read_exact(part).map_err(err)?;
        io.clear();
        io.extend(part.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)));
        chain.process(&mut io);
        a.feed_interleaved(&io, 2);
        left -= n as u64;
        go_on(tell, 1.0 - left as f32 / total.max(1) as f32)?;
    }
    a.finish().map_err(|e| format!("what was heard is {e}"))
}
