//! A game video's sound (Settings → "Game video sound"). The ffmpeg that decodes the video's
//! pictures also writes its sound, as plain 16-bit stereo samples, onto a second pipe, so the two
//! come from one timeline and loop together. This helper reads the samples and hands them to the
//! mixer (audio.rs) in step with the pictures: never more than `LEAD_SECS` ahead of the last
//! frame read, so a waiting or paused video is silent, and only while the renderer says it may be
//! heard (`Shared::heard`), fading in and out. A video without a sound track never reaches the
//! mixer: nothing is handed on until there is something to hear.

use super::super::decode::RATE;
use super::Shared;
use crossbeam_channel::{Receiver, Sender, TrySendError};
use std::collections::VecDeque;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Stereo frames in a block handed to the mixer (10 ms).
pub const BLOCK: usize = RATE as usize / 100;
/// The sound is handed on this far ahead of the picture: what the mixer keeps queued.
pub const LEAD_SECS: f64 = 0.1;
/// Fading in when it may be heard, and out when it may not.
pub const FADE_SECS: f32 = 0.15;
/// Blocks waiting for the mixer at most (more are dropped while it isn't taking them).
pub const QUEUE: usize = 32;
/// Sound read further ahead of the picture than this is dropped, oldest first (only a file
/// whose sound runs on past its pictures gets there: ffmpeg waits for the pictures to be read).
const MAX_AHEAD_SECS: usize = 10;

/// Where a video's sound goes: the app's mixer (`audio::Audio::video_sound`), or a test's.
pub type Sink = Arc<dyn Fn(Receiver<Vec<f32>>) + Send + Sync>;

/// The sound side of a video's decoder.
pub trait SoundSource: Send {
    /// Like `Read::read`, but never waiting: `WouldBlock` = nothing new yet, `Ok(0)` = the end.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
}

/// ffmpeg's sound pipe, read without waiting.
pub struct Pipe(pub std::fs::File);

impl SoundSource for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        io::Read::read(&mut self.0, buf)
    }
}

/// A test tone standing in for a video's sound (tests, `LODESTAR_FAKE_VIDEO`): a soft 440 Hz
/// tone as fast as real time allows (a little ahead, like ffmpeg), `plays` × two seconds.
pub struct FakeSound {
    started: std::time::Instant,
    made: usize,
    end: Option<usize>,
}

impl FakeSound {
    pub fn plays(plays: u32) -> FakeSound {
        let end = (plays > 0).then(|| plays as usize * super::FAKE_PLAY * RATE as usize / super::FPS as usize);
        FakeSound { started: std::time::Instant::now(), made: 0, end }
    }

    /// Sample `n` of the tone.
    pub fn sample(n: usize) -> i16 {
        ((n as f64 * 440.0 * std::f64::consts::TAU / f64::from(RATE)).sin() * 8000.0) as i16
    }
}

impl SoundSource for FakeSound {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let ready = ((self.started.elapsed().as_secs_f64() + 0.3) * f64::from(RATE)) as usize;
        let ready = self.end.map_or(ready, |e| ready.min(e));
        if self.end.is_some_and(|e| self.made >= e) {
            return Ok(0);
        }
        let n = ready.saturating_sub(self.made).min(buf.len() / 4);
        if n == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        for (i, f) in buf.as_chunks_mut::<4>().0.iter_mut().take(n).enumerate() {
            let s = Self::sample(self.made + i).to_le_bytes();
            f.copy_from_slice(&[s[0], s[1], s[0], s[1]]);
        }
        self.made += n;
        Ok(n * 4)
    }
}

/// The helper's loop: read the samples as they come, hand on those the picture has reached
/// (`fps`: the frames a second the pictures are read at), until the sound ends or `quit`.
pub(super) fn pump(mut src: Box<dyn SoundSource>, sh: &Shared, fps: u32, sink: &Sink, quit: &AtomicBool) {
    let mut bytes = vec![0u8; 16 * 1024];
    let mut carry: Vec<u8> = Vec::new();
    // Interleaved samples read but not handed on yet.
    let mut ahead: VecDeque<f32> = VecDeque::new();
    // Frames handed on or dropped: where the sound is.
    let mut used = 0u64;
    let mut gain = 0.0f32;
    let step = 1.0 / (FADE_SECS * RATE as f32);
    let mut way: Option<Way> = None;
    let mut ended = false;
    loop {
        if quit.load(Ordering::Relaxed) || sh.stop.load(Ordering::Relaxed) {
            return;
        }
        // Whatever has come, never waiting: the picture side must not wait on the sound.
        while !ended && carry.len() < 1 << 16 {
            match src.read(&mut bytes) {
                Ok(0) => ended = true,
                Ok(n) => carry.extend_from_slice(&bytes[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => ended = true,
            }
        }
        let whole = carry.len() / 4 * 4;
        ahead.extend(carry[..whole].as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0));
        carry.drain(..whole);
        let max = MAX_AHEAD_SECS * RATE as usize * 2;
        if ahead.len() > max {
            let n = ahead.len() - max;
            ahead.drain(..n);
            used += n as u64 / 2;
        }
        // Hand on what the picture has reached.
        let shown = sh.frames.load(Ordering::Acquire) as f64 / f64::from(fps.max(1));
        let due = ((shown + LEAD_SECS) * f64::from(RATE)) as u64;
        let target = if sh.heard() { 1.0 } else { 0.0 };
        while ahead.len() >= BLOCK * 2 && used + BLOCK as u64 <= due {
            let mut block: Vec<f32> = ahead.drain(..BLOCK * 2).collect();
            used += BLOCK as u64;
            if gain == 0.0 && target == 0.0 {
                // Not to be heard: dropped, keeping the place. The mixer may take another
                // video's sound meanwhile, so the next heard stretch opens a new way.
                way = None;
                continue;
            }
            for f in block.as_chunks_mut::<2>().0 {
                gain = if target > gain { (gain + step).min(target) } else { (gain - step).max(target) };
                f[0] *= gain;
                f[1] *= gain;
            }
            send(&mut way, block, sink);
        }
        if ended && ahead.len() < BLOCK * 2 {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The way to the mixer. A copy of its far end lets the oldest block make room for a new one,
/// so what waits for the mixer is always the latest.
struct Way {
    tx: Sender<Vec<f32>>,
    rx: Receiver<Vec<f32>>,
    /// Full since (`super::super::clock()`): the mixer isn't taking any.
    full_since: Option<f64>,
}

/// A mixer not taking any sound for this long while it is to be heard has gone (sounds were
/// turned off and on): a new way is opened.
const LOST_SECS: f64 = 0.5;

/// Hand a block to the mixer, opening the way on the first (again if the mixer lost it).
fn send(way: &mut Option<Way>, block: Vec<f32>, sink: &Sink) {
    let w = way.get_or_insert_with(|| {
        let (tx, rx) = crossbeam_channel::bounded(QUEUE);
        sink(rx.clone());
        Way { tx, rx, full_since: None }
    });
    match w.tx.try_send(block) {
        Ok(()) => w.full_since = None,
        Err(TrySendError::Full(b)) => {
            let _ = w.rx.try_recv();
            let _ = w.tx.try_send(b);
            let now = super::super::clock();
            if now - *w.full_since.get_or_insert(now) > LOST_SECS {
                *way = None;
            }
        }
        Err(TrySendError::Disconnected(_)) => *way = None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;

    /// How often a test sink was opened, and every sample it was handed.
    type Kept = Arc<Mutex<(usize, Vec<f32>)>>;

    /// A sink keeping every block it was handed, and how often it was opened.
    fn keeping() -> (Sink, Kept) {
        let got = Arc::new(Mutex::new((0, Vec::new())));
        let g = got.clone();
        let sink: Sink = Arc::new(move |rx: Receiver<Vec<f32>>| {
            g.lock().0 += 1;
            let g = g.clone();
            std::thread::spawn(move || {
                for b in rx {
                    g.lock().1.extend(b);
                }
            });
        });
        (sink, got)
    }

    /// Samples already there, all at once (like a pipe ffmpeg filled ahead).
    struct Ready(Vec<u8>, usize);
    impl SoundSource for Ready {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.1 >= self.0.len() {
                return Ok(0);
            }
            let n = buf.len().min(self.0.len() - self.1);
            buf[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
            self.1 += n;
            Ok(n)
        }
    }

    fn tone(secs: f64) -> Ready {
        let n = (secs * f64::from(RATE)) as usize;
        Ready(
            (0..n)
                .flat_map(|i| [FakeSound::sample(i).to_le_bytes(), FakeSound::sample(i).to_le_bytes()])
                .flatten()
                .collect(),
            0,
        )
    }

    fn wait(cond: impl Fn() -> bool) -> bool {
        let t0 = std::time::Instant::now();
        // Generous: the whole suite runs in parallel, often on a busy machine.
        while t0.elapsed() < Duration::from_secs(30) {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn the_sound_keeps_to_the_picture_and_is_heard_only_when_allowed() {
        let sh = Arc::new(Shared::default());
        let (sink, got) = keeping();
        let quit = Arc::new(AtomicBool::new(false));
        let (s2, q2) = (sh.clone(), quit.clone());
        // Heard (said again and again, as the renderer does every frame, on a thread of its
        // own so a busy machine can't let it lapse between the steps below), but no picture
        // yet: only the lead is handed on.
        let drawing = Arc::new(AtomicBool::new(true));
        let renderer = {
            let (sh, drawing, quit) = (sh.clone(), drawing.clone(), quit.clone());
            std::thread::spawn(move || {
                while !quit.load(Ordering::Relaxed) {
                    if drawing.load(Ordering::Relaxed) {
                        sh.hear(true);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            })
        };
        let t = std::thread::spawn(move || pump(Box::new(tone(5.0)), &s2, 24, &sink, &q2));
        assert!(wait(|| got.lock().1.len() >= (LEAD_SECS * f64::from(RATE)) as usize * 2 - BLOCK * 2));
        std::thread::sleep(Duration::from_millis(50));
        let lead = got.lock().1.len() / 2;
        assert!(lead <= (LEAD_SECS * f64::from(RATE)) as usize, "no further than the picture allows: {lead}");
        assert_eq!(got.lock().0, 1, "one way to the mixer");
        // A second of pictures, one at a time as a player shows them: a second more of sound.
        // (All at once would hand the sink more blocks than its queue keeps, and a starved
        // sink thread on a busy machine would see only the newest.)
        for f in 1..=24 {
            sh.frames.store(f, Ordering::Release);
            std::thread::sleep(Duration::from_millis(1000 / 24));
        }
        let reached = wait(|| got.lock().1.len() / 2 >= RATE as usize + lead - BLOCK);
        // One lock at a time: a second lock in the same message would wait on the first.
        let (heard, ways) = {
            let g = got.lock();
            (g.1.len() / 2, g.0)
        };
        assert!(reached, "{heard} {lead} ways {ways}");
        let samples = got.lock().1.clone();
        assert!(samples[0].abs() < 0.01, "fades in from silence");
        let peak = samples[RATE as usize..].iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.2, "then at full strength: {peak}");
        // Not to be heard: fades out, then nothing more is handed on.
        drawing.store(false, Ordering::Relaxed);
        // Past the renderer thread's last "heard" before saying otherwise.
        std::thread::sleep(Duration::from_millis(50));
        sh.hear(false);
        sh.frames.store(48, Ordering::Release);
        std::thread::sleep(Duration::from_millis(100));
        let after = got.lock().1.len();
        sh.frames.store(72, Ordering::Release);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(got.lock().1.len(), after, "silent while not heard");
        // Copied out: a borrow would keep the lock (and the sink thread waiting) until the end.
        let faded: Vec<f32> = got.lock().1[after - 2..].to_vec();
        assert!(faded.iter().all(|s| s.abs() < 0.01), "faded out: {faded:?}");
        quit.store(true, Ordering::Relaxed);
        t.join().unwrap();
        renderer.join().unwrap();
    }

    #[test]
    fn a_sound_never_heard_never_reaches_the_mixer() {
        let sh = Shared::default();
        sh.frames.store(1_000_000, Ordering::Release);
        let (sink, got) = keeping();
        pump(Box::new(tone(1.0)), &sh, 24, &sink, &AtomicBool::new(false));
        assert_eq!(got.lock().0, 0, "no way to the mixer opened");
        // A video without a sound track: ends at once, nothing handed on.
        sh.hear(true);
        pump(Box::new(Ready(vec![], 0)), &sh, 24, &sink, &AtomicBool::new(false));
        assert_eq!(got.lock().0, 0);
    }
}
