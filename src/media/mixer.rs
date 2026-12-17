//! Mixing navigation sounds, background music and a game video's sound into the player's
//! sample stream. While the video is heard, the music steps down under it and comes back after.

use super::audio::Sound;
use super::decode::RATE;
use crossbeam_channel::{Receiver, TryRecvError};
use std::collections::HashMap;
use std::sync::Arc;

/// Sounds playing at once (more: the oldest stops).
const MAX_VOICES: usize = 8;
/// Music fades in / out over this long.
pub const FADE_SECS: f32 = 0.8;
/// Music sits under the navigation sounds.
const MUSIC_LEVEL: f32 = 0.55;
/// The music's level while a game video is heard (of its own).
const DUCKED: f32 = 0.2;
/// The music steps down and comes back over this long.
const DUCK_SECS: f32 = 0.4;
/// The music stays down this long after the video's sound stops (the next game's video may be
/// about to start).
const DUCK_HOLD_SECS: f32 = 1.5;
/// A game video's sound fades in and out over this long when it is allowed or not.
const VIDEO_FADE_SECS: f32 = 0.15;
/// More of a video's sound than this waiting (blocks of 10 ms): the mixer wasn't taking it,
/// so the oldest go, down to `VIDEO_KEEP` (what the sound is handed on ahead of the picture).
const VIDEO_MAX_QUEUED: usize = 20;
const VIDEO_KEEP: usize = 10;

struct Voice {
    sound: Sound,
    pcm: Arc<Vec<f32>>,
    pos: usize,
}

/// Background music being played: blocks of samples from a decoder thread.
pub struct Music {
    rx: Receiver<Vec<f32>>,
    cur: Vec<f32>,
    pos: usize,
    /// The decoder finished (or failed) and everything it sent was played.
    pub ended: bool,
    /// Samples played (0 = the file gave nothing).
    pub played: usize,
}

impl Music {
    pub fn new(rx: Receiver<Vec<f32>>) -> Music {
        Music { rx, cur: Vec::new(), pos: 0, ended: false, played: 0 }
    }

    /// Samples are waiting.
    fn pending(&self) -> bool {
        self.pos + 1 < self.cur.len() || !self.rx.is_empty()
    }

    /// Drop the oldest blocks waiting beyond `keep` when more than `max` wait.
    fn trim(&mut self, max: usize, keep: usize) {
        if self.rx.len() > max {
            for _ in keep..self.rx.len() {
                let _ = self.rx.try_recv();
            }
        }
    }

    /// The next stereo sample pair, None when none is ready (still decoding: silence) or ended.
    fn next(&mut self) -> Option<[f32; 2]> {
        while self.pos + 1 >= self.cur.len() {
            match self.rx.try_recv() {
                Ok(b) => {
                    self.cur = b;
                    self.pos = 0;
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    self.ended = true;
                    return None;
                }
            }
        }
        let s = [self.cur[self.pos], self.cur[self.pos + 1]];
        self.pos += 2;
        self.played += 2;
        Some(s)
    }
}

#[derive(Default)]
pub struct Mixer {
    sounds: HashMap<Sound, Arc<Vec<f32>>>,
    voices: Vec<Voice>,
    /// 0..1 (already shaped by `gain_for`).
    pub volume: f32,
    pub music: Option<Music>,
    music_gain: f32,
    /// 1 = music on, 0 = fading out / off.
    pub music_target: f32,
    /// The selected game's video's sound (`video::sound`), already faded in and out there.
    pub video: Option<Music>,
    /// Its own volume (shaped by `gain_for`), apart from `volume`.
    pub video_volume: f32,
    /// It may be heard (Lodestar in front in controller mode, the setting on): else it fades
    /// out here and what comes is dropped.
    pub video_on: bool,
    video_gain: f32,
    /// Frames until the video counts as quiet again (after its last sample).
    video_heard: usize,
    /// How far the music is stepped down (0 = not, 1 = to `DUCKED`).
    duck: f32,
}

/// Volume percent → gain (a squared curve sounds even across the range).
pub fn gain_for(percent: u8) -> f32 {
    let v = percent.min(100) as f32 / 100.0;
    v * v
}

impl Mixer {
    pub fn set_sounds(&mut self, s: HashMap<Sound, Arc<Vec<f32>>>) {
        self.sounds = s;
        self.voices.clear();
    }

    pub fn play(&mut self, s: Sound) {
        let Some(pcm) = self.sounds.get(&s).cloned() else {
            return;
        };
        // The same sound again (scrolling fast): restart it instead of piling up.
        self.voices.retain(|v| v.sound != s);
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push(Voice { sound: s, pcm, pos: 0 });
    }

    pub fn stop_sounds(&mut self) {
        self.voices.clear();
    }

    /// Something can be heard (or is about to be): sounds playing, music not faded out, or a
    /// game video's sound coming or just heard.
    pub fn busy(&self) -> bool {
        !self.voices.is_empty()
            || self.music.is_some() && (self.music_gain > 0.0 || self.music_target > 0.0)
            || self.video_heard > 0
            || self.video_on && self.video.as_ref().is_some_and(Music::pending)
    }

    /// The music has faded out completely.
    pub fn music_silent(&self) -> bool {
        self.music_gain <= 0.0 && self.music_target <= 0.0
    }

    /// Fill `out` (interleaved stereo) with the next samples.
    pub fn mix(&mut self, out: &mut [i16]) {
        let step = 1.0 / (FADE_SECS * RATE as f32);
        let video_step = 1.0 / (VIDEO_FADE_SECS * RATE as f32);
        let duck_step = 1.0 / (DUCK_SECS * RATE as f32);
        if let Some(v) = &mut self.video {
            v.trim(VIDEO_MAX_QUEUED, VIDEO_KEEP);
        }
        for frame in out.as_chunks_mut::<2>().0 {
            let mut l = 0.0f32;
            let mut r = 0.0f32;
            for v in &mut self.voices {
                if v.pos + 1 < v.pcm.len() {
                    l += v.pcm[v.pos];
                    r += v.pcm[v.pos + 1];
                    v.pos += 2;
                }
            }
            if self.music_gain != self.music_target {
                self.music_gain = if self.music_gain < self.music_target {
                    (self.music_gain + step).min(self.music_target)
                } else {
                    (self.music_gain - step).max(self.music_target)
                };
            }
            let video_target = if self.video_on { 1.0 } else { 0.0 };
            self.video_gain = if self.video_gain < video_target {
                (self.video_gain + video_step).min(video_target)
            } else {
                (self.video_gain - video_step).max(video_target)
            };
            let (mut vl, mut vr) = (0.0, 0.0);
            if let Some(v) = &mut self.video
                && let Some([a, b]) = v.next()
                && self.video_gain > 0.0
            {
                let g = self.video_gain * self.video_volume;
                (vl, vr) = (a * g, b * g);
                self.video_heard = (DUCK_HOLD_SECS * RATE as f32) as usize;
            }
            self.video_heard = self.video_heard.saturating_sub(1);
            let duck_target = if self.video_heard > 0 { 1.0 } else { 0.0 };
            self.duck = if self.duck < duck_target {
                (self.duck + duck_step).min(duck_target)
            } else {
                (self.duck - duck_step).max(duck_target)
            };
            if self.music_gain > 0.0
                && let Some(m) = &mut self.music
                && let Some([ml, mr]) = m.next()
            {
                let g = self.music_gain * self.music_gain * MUSIC_LEVEL * (1.0 - self.duck * (1.0 - DUCKED));
                l += ml * g;
                r += mr * g;
            }
            frame[0] = to_i16(l * self.volume + vl);
            frame[1] = to_i16(r * self.volume + vr);
        }
        self.voices.retain(|v| v.pos + 1 < v.pcm.len());
        if self.video.as_ref().is_some_and(|v| v.ended) {
            self.video = None;
        }
    }
}

fn to_i16(v: f32) -> i16 {
    // Soft limit instead of hard clipping when several sounds add up.
    let v = if v.abs() > 0.9 { v.signum() * (0.9 + (v.abs() - 0.9).tanh() * 0.1) } else { v };
    (v.clamp(-1.0, 1.0) * 32767.0) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixer_with(s: Sound, pcm: Vec<f32>) -> Mixer {
        let mut m = Mixer { volume: 1.0, ..Default::default() };
        m.set_sounds(HashMap::from([(s, Arc::new(pcm))]));
        m
    }

    #[test]
    fn plays_sounds_once_then_silence() {
        let mut m = mixer_with(Sound::Select, vec![0.5; 20]);
        let mut out = [0i16; 32];
        m.mix(&mut out);
        assert!(out.iter().all(|s| *s == 0), "nothing played yet");
        m.play(Sound::Select);
        m.play(Sound::Back); // no such sound loaded: ignored
        assert!(m.busy());
        m.mix(&mut out);
        assert_eq!(out[..20], [16383; 20]);
        assert!(out[20..].iter().all(|s| *s == 0));
        assert!(!m.busy(), "done");
    }

    #[test]
    fn the_same_sound_restarts_and_volume_scales() {
        let mut m = mixer_with(Sound::Scroll, vec![0.25; 8]);
        m.volume = gain_for(50);
        m.play(Sound::Scroll);
        m.play(Sound::Scroll);
        let mut out = [0i16; 8];
        m.mix(&mut out);
        assert_eq!(out[0], (0.25 * 0.25 * 32767.0) as i16, "one voice (not two added) at a quarter gain");
        assert_eq!(gain_for(0), 0.0);
        assert_eq!(gain_for(100), 1.0);
    }

    #[test]
    fn loud_mixes_are_limited() {
        let mut m = Mixer { volume: 1.0, ..Default::default() };
        m.set_sounds(Sound::ALL.iter().map(|s| (*s, Arc::new(vec![0.9; 4]))).collect());
        for s in Sound::ALL {
            m.play(s);
        }
        let mut out = [0i16; 4];
        m.mix(&mut out);
        assert!(out[0] > 29000, "near full scale, not wrapped: {}", out[0]);
    }

    #[test]
    fn music_fades_in_and_out() {
        let (tx, rx) = crossbeam_channel::bounded(4);
        let mut m = Mixer { volume: 1.0, ..Default::default() };
        m.music = Some(Music::new(rx));
        m.music_target = 1.0;
        let fade = (FADE_SECS * RATE as f32) as usize;
        std::thread::spawn(move || {
            for _ in 0..8 {
                if tx.send(vec![0.5; fade]).is_err() {
                    break;
                }
            }
        });
        let mut out = vec![0i16; fade * 2];
        let mut got = vec![];
        for _ in 0..200 {
            m.mix(&mut out);
            got.extend_from_slice(&out);
            if got.iter().rev().take(10).all(|s| *s > 9000) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let last = *got.last().unwrap();
        assert!((9000..9100).contains(&last), "full level = 0.5 × MUSIC_LEVEL: {last}");
        m.music_target = 0.0;
        m.mix(&mut out);
        m.mix(&mut out);
        assert!(m.music_silent());
        assert_eq!(*out.last().unwrap(), 0, "faded out");
    }

    /// Music at a steady level from a thread, for as long as the test runs.
    fn steady_music(m: &mut Mixer) {
        let (tx, rx) = crossbeam_channel::bounded(4);
        std::thread::spawn(move || while tx.send(vec![0.5; 4800]).is_ok() {});
        m.music = Some(Music::new(rx));
        m.music_target = 1.0;
    }

    /// A game video's sound at a steady `level`, handed on 10 ms at a time as it is mixed.
    struct Feed {
        tx: Option<crossbeam_channel::Sender<Vec<f32>>>,
        level: f32,
        /// Blocks still to come.
        left: usize,
    }

    impl Feed {
        fn start(m: &mut Mixer, level: f32, blocks: usize) -> Feed {
            let (tx, rx) = crossbeam_channel::unbounded();
            m.video = Some(Music::new(rx));
            Feed { tx: Some(tx), level, left: blocks }
        }
    }

    /// Mix `secs` (feeding the video's sound, if any) and give the last frame's left sample.
    fn run(m: &mut Mixer, secs: f32, mut feed: Option<&mut Feed>) -> i16 {
        let mut out = vec![0i16; 480 * 2];
        for _ in 0..(secs * 100.0).round() as usize {
            if let Some(f) = feed.as_deref_mut() {
                if f.left > 0 {
                    f.left -= 1;
                    let _ = f.tx.as_ref().unwrap().send(vec![f.level; 960]);
                } else {
                    f.tx = None; // the sound ended
                }
            }
            // The music's decoder keeps up (a real one is ahead).
            for _ in 0..200 {
                if m.music.as_ref().is_none_or(|x| !x.rx.is_empty()) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_micros(50));
            }
            m.mix(&mut out);
        }
        out[out.len() - 2]
    }

    #[test]
    fn a_game_videos_sound_plays_at_its_own_volume_and_the_music_steps_down_under_it() {
        let mut m = Mixer { volume: gain_for(50), video_volume: 1.0, video_on: true, ..Default::default() };
        steady_music(&mut m);
        let full = run(&mut m, 1.0, None);
        assert!(full > 1000, "the music plays: {full}");
        // The video's sound: 1.5 seconds of a steady level.
        let mut feed = Feed::start(&mut m, 0.25, 150);
        let under = run(&mut m, 0.9, Some(&mut feed));
        assert!(m.video_heard > 0);
        let video = (0.25 * 32767.0) as i32;
        let music = i32::from(under) - video;
        // At its own volume (1.0), not the sounds' (a quarter), over the music stepped down.
        assert!((music - i32::from(full) / 5).abs() < 60, "music down to a fifth: {music} of {full}");
        // The video's sound ends: the music stays down a moment, then comes back.
        let held = run(&mut m, 1.0, Some(&mut feed));
        assert!(i32::from(held) < i32::from(full) / 2, "still down just after: {held}");
        assert!(m.video.is_none(), "an ended sound is let go");
        let back = run(&mut m, 2.0, None);
        assert!((i32::from(back) - i32::from(full)).abs() < 30, "back to its level: {back} of {full}");
        assert_eq!(m.video_heard, 0);
    }

    #[test]
    fn a_game_videos_sound_fades_out_when_not_allowed_and_isnt_kept() {
        let mut m = Mixer { volume: 1.0, video_volume: 1.0, video_on: true, ..Default::default() };
        let mut feed = Feed::start(&mut m, 0.5, 1000);
        let _ = feed.tx.as_ref().unwrap().send(vec![0.5; 960]);
        assert!(m.busy(), "a video's sound waiting: the player is wanted");
        let loud = run(&mut m, 0.3, Some(&mut feed));
        assert!(loud > 15000, "faded in: {loud}");
        // Lodestar left the front: faded out over a short moment, then nothing heard.
        m.video_on = false;
        let out = run(&mut m, 0.2, Some(&mut feed));
        assert_eq!(out, 0, "faded out");
        assert_eq!(run(&mut m, 0.3, Some(&mut feed)), 0, "nothing heard while not allowed");
        // Many blocks waiting when it comes back (the mixer wasn't taking them): only the latest.
        m.video_on = true;
        for _ in 0..40 {
            feed.tx.as_ref().unwrap().send(vec![0.5; 960]).unwrap();
        }
        let mut out = vec![0i16; 2];
        m.mix(&mut out);
        assert!(m.video.as_ref().unwrap().rx.len() <= VIDEO_KEEP, "old ones dropped");
    }

    #[test]
    fn a_silent_mixer_doesnt_want_the_player_for_a_video_not_allowed() {
        let mut m = Mixer::default();
        let (tx, rx) = crossbeam_channel::unbounded();
        tx.send(vec![0.5; 960]).unwrap();
        m.video = Some(Music::new(rx));
        assert!(!m.busy(), "not allowed: no player opened for it");
        m.video_on = true;
        assert!(m.busy());
    }

    #[test]
    fn music_ends_when_the_decoder_stops() {
        let (tx, rx) = crossbeam_channel::bounded(1);
        tx.send(vec![0.1; 4]).unwrap();
        drop(tx);
        let mut m = Music::new(rx);
        assert!(m.next().is_some() && m.next().is_some());
        assert!(m.next().is_none() && m.ended);
        assert_eq!(m.played, 4);
    }
}
