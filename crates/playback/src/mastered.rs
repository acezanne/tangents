//! tangents fork: a 24-bit capture (see `session_rec`) heard as it was played: its pad undone,
//! then the mastering effects kept with it, then main's fader as it was. The file is only read.
//! What comes out has the file's length: the effects' delay is taken off its start and run out at
//! its end.

use crate::session_rec::{HEADER, Lap, frame_bytes, frames_in, header};
use soundcraft_mix::mastering::{CHAIN_BLOCK, Chain};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

/// The effects a capture is heard through: a [`Chain`] (an export), or the main channel of a
/// player's session, whose audio thread the caller runs (listening: the player keeps the
/// plug-ins, their windows, states and meters as it does for the project).
pub trait Effects: Send {
    /// Starts afresh, the next sound at frame `from`.
    fn start(&mut self, from: u64);
    /// Their delay in frames.
    fn delay(&self) -> usize;
    /// `io` (stereo, interleaved) through them, in place.
    fn run(&mut self, io: &mut [f32]);
}

impl Effects for Chain {
    fn start(&mut self, from: u64) {
        self.reset();
        self.seek(from);
    }

    fn delay(&self) -> usize {
        self.latency()
    }

    fn run(&mut self, io: &mut [f32]) {
        self.process(io);
    }
}

impl Effects for crate::Driver {
    fn start(&mut self, from: u64) {
        self.feed_start(from);
    }

    fn delay(&self) -> usize {
        self.feed_delay()
    }

    fn run(&mut self, io: &mut [f32]) {
        self.feed(io);
    }
}

/// What a capture is heard through. The effects are shared with the UI, which drops them.
#[derive(Clone)]
pub struct Through {
    /// The gain that undoes the pad, and the fader after the effects.
    pub pre: f32,
    pub post: f32,
    pub chain: Arc<Mutex<dyn Effects>>,
}

/// A capture being read through its mastering, block by block.
pub struct Mastered {
    file: File,
    through: Through,
    rate: u32,
    from: u64,
    total: u64,
    /// The file's frame read next, frames still to give, and frames of delay to drop.
    at: u64,
    left: u64,
    skip: u64,
    /// What it goes round or ends after (see [`Lap`]; one it met where it began).
    lap: Option<Lap>,
    bytes: Vec<u8>,
}

impl Mastered {
    /// The capture at `path` from frame `from`, the effects starting afresh there.
    pub fn open(path: &Path, from: u64, through: &Through) -> Result<Mastered, String> {
        Mastered::open_lap(path, from, through, None)
    }

    /// As [`Mastered::open`], round `lap` or to its end: the file is read on from the lap's
    /// start, the effects running on over the seam.
    pub fn open_lap(path: &Path, from: u64, through: &Through, lap: Option<Lap>) -> Result<Mastered, String> {
        let err = |e: std::io::Error| format!("{}: {e}", path.display());
        if frame_bytes(path) != 6 {
            return Err(format!("{}: not a 24-bit capture", path.display()));
        }
        let mut file = File::open(path).map_err(err)?;
        let mut h = [0u8; HEADER as usize];
        file.read_exact(&mut h).map_err(err)?;
        let rate = u32::from_le_bytes([h[24], h[25], h[26], h[27]]);
        let total = frames_in(path);
        let from = from.min(total);
        file.seek(SeekFrom::Start(HEADER + from * 6)).map_err(err)?;
        let skip = {
            let mut chain = through.chain.lock().unwrap_or_else(PoisonError::into_inner);
            chain.start(from);
            chain.delay() as u64
        };
        let lap = lap.map(|l| Lap { to: l.to.min(total), ..l }).filter(|l| l.holds(from));
        let left = match lap {
            Some(l) if l.round => u64::MAX,
            Some(l) => l.to - from,
            None => total - from,
        };
        Ok(Mastered { file, through: through.clone(), rate, from, total, at: from, left, skip, lap, bytes: Vec::new() })
    }

    /// The lap it goes round or ends after.
    pub fn lap(&self) -> Option<Lap> {
        self.lap
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn from(&self) -> u64 {
        self.from
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    /// The next frames into `out` (stereo, interleaved; it may be left empty while the effects'
    /// delay fills). False: all were given.
    pub fn next(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        out.clear();
        if self.left == 0 {
            return Ok(false);
        }
        // A block of the file: round the lap, on from its start; past the end, less.
        let end = self.lap.map_or(self.total, |l| l.to);
        self.bytes.clear();
        let mut want = CHAIN_BLOCK as u64;
        while want > 0 {
            if self.at >= end {
                let Some(l) = self.lap.filter(|l| l.round) else { break };
                self.file.seek(SeekFrom::Start(HEADER + l.from * 6)).map_err(|e| e.to_string())?;
                self.at = l.from;
            }
            let n = (end - self.at).min(want);
            let had = self.bytes.len();
            self.bytes.resize(had + n as usize * 6, 0);
            let Some(into) = self.bytes.get_mut(had..) else { break };
            self.file.read_exact(into).map_err(|e| e.to_string())?;
            self.at += n;
            want -= n;
        }
        let pre = self.through.pre;
        out.extend(self.bytes.as_chunks::<3>().0.iter().map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0 * pre));
        // Past the end: silence, which runs the delay out.
        out.resize(CHAIN_BLOCK * 2, 0.0);
        self.through.chain.lock().unwrap_or_else(PoisonError::into_inner).run(out);
        let post = self.through.post;
        out.iter_mut().for_each(|x| *x *= post);
        let drop = self.skip.min(CHAIN_BLOCK as u64);
        self.skip -= drop;
        out.drain(..drop as usize * 2);
        out.truncate(usize::try_from(self.left.saturating_mul(2)).unwrap_or(usize::MAX));
        self.left = self.left.saturating_sub((out.len() / 2) as u64);
        Ok(true)
    }
}

/// Renders the capture `src` through its mastering into a new 32-bit float WAV at `dst`; `tell`
/// hears how far it is (0…1) and says whether to go on. Returns the frames written.
pub fn render(src: &Path, dst: &Path, through: &Through, mut tell: impl FnMut(f32) -> bool) -> Result<u64, String> {
    let err = |e: std::io::Error| format!("{}: {e}", dst.display());
    let mut m = Mastered::open(src, 0, through)?;
    let mut to = BufWriter::new(File::create(dst).map_err(err)?);
    to.write_all(&header(m.rate, m.total, false)).map_err(err)?;
    let (mut buf, mut done) = (Vec::new(), 0u64);
    while m.next(&mut buf)? {
        for x in &buf {
            to.write_all(&x.to_le_bytes()).map_err(err)?;
        }
        done += (buf.len() / 2) as u64;
        if !tell(done as f32 / m.total.max(1) as f32) {
            return Err("stopped".into());
        }
    }
    to.flush().map_err(err)?;
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_rec::{Listen, Listening, SessionCapture, SessionTap};
    use soundcraft_model::Insert;

    fn brick() -> Insert {
        let mut i = Insert::new("tg-brick");
        i.params.insert("amount".into(), 0.9);
        i
    }

    /// tg-match holding a reference brighter and louder than the mix it was analysed on.
    fn matched() -> Insert {
        use soundcraft_dsp::plugins::matching::{Side, profile::Profile, stored};
        let shape = |tilt: f32| std::array::from_fn(|i| -40.0 + tilt * i as f32);
        let reference = Profile { bands: shape(0.1), lufs: -12.0, side_db: -9.0, secs: 30.0 };
        let mix = Profile { bands: shape(0.0), lufs: -15.0, side_db: -12.0, secs: 30.0 };
        let mut i = Insert::new("tg-match");
        let all = stored(Side::Reference, &reference).into_iter().chain(stored(Side::Mix, &mix));
        i.params.extend(all.map(|(k, v)| (k.to_string(), v)));
        i
    }

    /// The export of a capture through tg-match and the brick is the live chain's sound with the
    /// delay the chain reports taken off: as long as the capture, nothing of it lost at the end.
    #[test]
    fn an_export_through_a_match_is_the_live_sound_at_its_reported_delay() {
        let d = std::env::temp_dir().join(format!("tangents-mastered-match-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let tap = Arc::new(SessionTap::new(48_000));
        let (file, out) = (d.join("m.wav"), d.join("o.wav"));
        let cap = SessionCapture::start_cued(Arc::clone(&tap), &file, 48_000, None, Some(0.25)).unwrap();
        tap.cue(false);
        let n = 40_000;
        let x: Vec<f32> = (0..n).map(|i| (i as f32 * 0.04).sin() * 0.3 + (i as f32 * 0.9).sin() * 0.1).collect();
        let y: Vec<f32> = (0..n).map(|i| (i as f32 * 0.011).sin() * 0.2).collect();
        tap.write(&[x.clone(), y.clone()], n, None, 48_000);
        cap.finish().unwrap();
        let inserts = [matched(), brick()];
        let through = Through { pre: 4.0, post: 1.0, chain: Arc::new(Mutex::new(Chain::new(48_000, 120.0, &inserts))) };
        assert_eq!(render(&file, &out, &through, |_| true).unwrap(), n as u64);
        let got = floats(&out);
        // Live: the same sound through the same effects, in blocks of another size.
        let mut chain = Chain::new(48_000, 120.0, &inserts);
        chain.reset();
        let late = chain.latency();
        let mut live: Vec<f32> = x.iter().zip(&y).flat_map(|(l, r)| [*l, *r]).chain(vec![0.0; late * 2]).collect();
        for part in live.chunks_mut(2 * 300) {
            chain.process(part);
        }
        let alone = Chain::new(48_000, 120.0, &inserts[..1]).latency();
        assert!(alone > 0 && late > alone, "both report a delay: {alone} {late}");
        assert_eq!(got.len(), n * 2);
        let off = got.iter().zip(&live[late * 2..]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 1e-4, "{off}");
        let dry = got.as_chunks::<2>().0.iter().zip(x.iter().zip(&y)).map(|(g, (l, r))| (g[0] - l).abs().max((g[1] - r).abs())).fold(0.0, f32::max);
        assert!(dry > 0.01, "and the match works: {dry}");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn floats(p: &Path) -> Vec<f32> {
        std::fs::read(p).unwrap()[44..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
    }

    /// Round a lap, a capture is read on from the lap's start; to a lap's end, no further.
    #[test]
    fn a_capture_goes_round_a_lap_or_ends_at_its_end() {
        let d = std::env::temp_dir().join(format!("tangents-mastered-lap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let tap = Arc::new(SessionTap::new(48_000));
        let file = d.join("m.wav");
        let cap = SessionCapture::start_cued(Arc::clone(&tap), &file, 48_000, None, Some(1.0)).unwrap();
        tap.cue(false);
        // A ramp: every frame's level says which frame it is.
        let n = 6000;
        let x: Vec<f32> = (0..n).map(|i| i as f32 / n as f32 * 0.5).collect();
        tap.write(&[x.clone(), x.clone()], n, None, 48_000);
        cap.finish().unwrap();
        let through = || Through { pre: 1.0, post: 1.0, chain: Arc::new(Mutex::new(Chain::new(48_000, 120.0, &[]))) };
        let frames = |lap: Lap, from: u64, most: usize| {
            let mut m = Mastered::open_lap(&file, from, &through(), Some(lap)).unwrap();
            let (mut buf, mut all) = (Vec::new(), Vec::new());
            while all.len() < most && m.next(&mut buf).unwrap() {
                all.extend(buf.iter().step_by(2).map(|v| (v * 2.0 * n as f32).round() as u64));
            }
            all.truncate(most);
            all
        };
        let lap = Lap { from: 1000, to: 1700, round: true };
        let want: Vec<u64> = (500..1700).chain((1000..1700).cycle()).take(4000).collect();
        assert_eq!(frames(lap, 500, 4000), want);
        assert_eq!(frames(Lap { round: false, ..lap }, 500, 4000), (500..1700).collect::<Vec<_>>());
        // Begun past it: the rest of the file.
        assert_eq!(frames(lap, 5000, 4000), (5000..6000).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A capture rendered and listened to through its chain is what the live chain gave (its delay
    /// taken off), the file untouched.
    #[test]
    fn a_capture_through_its_chain_is_what_was_heard() {
        let d = std::env::temp_dir().join(format!("tangents-mastered-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let tap = Arc::new(SessionTap::new(48_000));
        let (file, out) = (d.join("m.wav"), d.join("o.wav"));
        let cap = SessionCapture::start_cued(Arc::clone(&tap), &file, 48_000, None, Some(0.25)).unwrap();
        tap.cue(false);
        let n = 30_000;
        let x: Vec<f32> = (0..n).map(|i| (i as f32 * 0.04).sin() * (0.3 + i as f32 / n as f32)).collect();
        tap.write(&[x.clone(), x.clone()], n, None, 48_000);
        cap.finish().unwrap();
        let before = std::fs::read(&file).unwrap();
        let through = Through { pre: 4.0, post: 0.5, chain: Arc::new(Mutex::new(Chain::new(48_000, 120.0, &[brick()]))) };
        assert_eq!(render(&file, &out, &through, |_| true).unwrap(), n as u64);
        let got = floats(&out);
        // Live: the sound at once through the same effect, then the fader.
        let mut chain = Chain::new(48_000, 120.0, &[brick()]);
        chain.reset();
        let late = chain.latency();
        let mut live: Vec<f32> = x.iter().flat_map(|v| [*v, *v]).chain(vec![0.0; late * 2]).collect();
        chain.process(&mut live);
        assert_eq!(got.len(), n * 2);
        let off = got.iter().zip(&live[late * 2..]).map(|(a, b)| (a - b * 0.5).abs()).fold(0.0, f32::max);
        assert!(late > 0 && off < 1e-4, "{late} {off}");
        // Listened to through a player's main channel: the same frames, and its meters.
        let mut doc = soundcraft_model::Session::default();
        doc.edit.click = false;
        let main = doc.add_track(soundcraft_model::TrackKind::Master, soundcraft_model::ChannelFormat::Stereo, None);
        if let Some(slot) = doc.track_mut(main).unwrap().mixer.inserts.first_mut() {
            *slot = Some(brick());
        }
        let (player, driver) = crate::Player::driven(Arc::new(doc));
        let chain: Arc<Mutex<dyn Effects>> = Arc::new(Mutex::new(driver));
        let listen = Arc::new(Listen::new(48_000));
        let l = Listening::start_through(&listen, &file, 0, &Through { chain: Arc::clone(&chain), ..through }).unwrap();
        let (mut heard, mut block) = (Vec::new(), vec![0.0f32; 512]);
        let t0 = std::time::Instant::now();
        while !l.finished() && t0.elapsed().as_secs() < 10 {
            let at = l.position() as usize;
            block.fill(0.0);
            listen.mix_into(&mut block, 2);
            let k = (l.position() as usize).saturating_sub(at);
            heard.extend_from_slice(&block[..k * 2]);
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        assert_eq!(heard.len(), got.len());
        let off = heard.iter().zip(&got).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 1e-4, "{off}");
        let mut m = crate::MeterSnapshot::default();
        assert!(player.take_meters(&mut m) && m.tracks[&main].brick.is_some());
        drop(l);
        assert_eq!(std::fs::read(&file).unwrap(), before);
        let _ = std::fs::remove_dir_all(&d);
    }
}
