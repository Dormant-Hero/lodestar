//! Navigation sounds and background music (controller mode). Off by default.
//!
//! `global().sync(..)` runs every logic pass with what the settings and the theme want and
//! whether Lodestar is in front without a game (cheap when nothing changed); `play(sound)` on a
//! button press. A helper thread exists only while sounds or music are on: it decodes the
//! sounds once, mixes, and feeds one long-running player process (player.rs). While another
//! window is in front of controller mode, the music fades out and waits where it was (it comes
//! back from there); a game or desktop mode ends it. Either way the player is closed.
//!
//! The selected game's video can be heard too (`video_sound`, off by default): its decoder
//! hands its sound over (`Audio::video_sound`) and the mixer plays it, the music stepping down
//! under it. Nothing is opened for a video that is never heard or has no sound.

use super::decode::{self, RATE};
use super::mixer::{Mixer, Music, gain_for};
use super::player::{Opener, SystemPlayer};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// What a sound is for (the names themes use for navigation sounds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Sound {
    /// Moving in a list or grid.
    Scroll,
    /// Moving between collections.
    CollectionBrowse,
    /// Jumping (LB / RB, letters).
    Jump,
    /// A: opening something.
    Select,
    /// B: going back, closing a menu.
    Back,
    Favorite,
    /// Starting a game.
    Launch,
}

impl Sound {
    pub const ALL: [Sound; 7] = [
        Sound::Scroll,
        Sound::CollectionBrowse,
        Sound::Jump,
        Sound::Select,
        Sound::Back,
        Sound::Favorite,
        Sound::Launch,
    ];

    /// The name themes use (`[sounds] scroll = "…"`).
    pub fn key(self) -> &'static str {
        match self {
            Sound::Scroll => "scroll",
            Sound::CollectionBrowse => "collection_browse",
            Sound::Jump => "jump",
            Sound::Select => "select",
            Sound::Back => "back",
            Sound::Favorite => "favorite",
            Sound::Launch => "launch",
        }
    }

    pub fn from_key(k: &str) -> Option<Sound> {
        Sound::ALL.into_iter().find(|s| s.key().eq_ignore_ascii_case(k.trim()))
    }
}

/// Where Lodestar stands, for its sounds and music.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presence {
    /// In front in controller mode without a game: sounds and music are heard.
    Front,
    /// Controller mode with another window in front, or Lodestar minimised or hidden: the music fades
    /// out and waits, then comes back from where it was.
    Away,
    /// A game runs, or desktop mode: the music fades out and ends.
    #[default]
    Off,
}

/// What the settings and the theme ask for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    pub sounds: bool,
    pub music: bool,
    /// 0..=100.
    pub volume: u8,
    /// The theme's own sound files (the rest use Lodestar's built-in sounds).
    pub sound_files: Vec<(Sound, PathBuf)>,
    /// Music files and folders (folders are searched).
    pub music_from: Vec<PathBuf>,
    /// The selected game's video is heard (Settings → "Game video sound").
    pub video_sound: bool,
    /// Its volume, 0..=100.
    pub video_volume: u8,
    /// `music_from` is the song chosen for where controller mode is (`music::place_song`): going
    /// to or from such a song fades between them; any other change cuts to the new music.
    pub place_song: bool,
    /// A song played once now, in any mode (Add music's preview), instead of the music; with
    /// a number of its own, so the same song can be played again.
    pub preview: Option<(u64, PathBuf)>,
}

impl Wanted {
    pub fn any(&self) -> bool {
        self.sounds || self.music || self.video_sound || self.preview.is_some()
    }

    /// From the controller settings, the theme, the added songs and where controller mode is.
    /// Music: the song chosen for the place, else the music folder chosen, else what
    /// Automatic plays (`music::sources`).
    pub fn from(
        c: &crate::config::ControllerConfig,
        theme: &crate::theme::Theme,
        home: &Path,
        own: &super::music::OwnMusic,
        place: &super::music::Place,
    ) -> Wanted {
        let sound_files =
            theme.file.sounds.iter().filter_map(|(k, p)| Some((Sound::from_key(k)?, theme.resolve(p)?))).collect();
        let folder = c.chosen_music_folder();
        let song = super::music::place_song(&c.place_songs, own, place);
        let place_song = song.is_some();
        let music_from = match (song, folder) {
            (Some(song), _) => vec![song],
            (None, Some(f)) => vec![PathBuf::from(f)],
            (None, None) => super::music::sources(c, theme, home, own),
        };
        let yours = place_song || folder.is_none() && own.play_with(theme, &c.theme_music(&theme.key));
        Wanted {
            sounds: c.sounds_enabled(&theme.file),
            music: c.music_enabled(&theme.file, yours),
            volume: c.volume.min(100),
            sound_files,
            music_from,
            place_song,
            video_sound: c.video_sound,
            video_volume: c.video_volume.min(100),
            preview: None,
        }
    }
}

/// Music files under `from` (folders searched three levels deep), sorted; at most 5000.
pub fn find_music(from: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(d: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if out.len() >= 5000 {
                return;
            }
            if p.is_dir() {
                if depth > 0 && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
                    walk(&p, depth - 1, out);
                }
            } else if super::ext_in(&p.to_string_lossy(), &super::AUDIO_EXTS) {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    for f in from {
        if f.is_dir() {
            walk(f, 3, &mut out);
        } else if f.is_file() && super::ext_in(&f.to_string_lossy(), &super::AUDIO_EXTS) {
            out.push(f.clone());
        }
    }
    out.dedup();
    out
}

/// What the settings page can tell the user.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// The player in use ("pw-cat" …); None = none found (when sounds are on).
    pub player: Option<&'static str>,
    /// Looked for a player and found none.
    pub no_player: bool,
    /// Songs found for the music (once looked).
    pub songs: Option<usize>,
    /// The number of the last song previewed that played to its end.
    pub preview_ended: u64,
    /// The song the music last started (not a preview), and how many songs it has started.
    pub song: Option<PathBuf>,
    pub songs_started: u64,
}

enum Cmd {
    Play(Sound),
    /// A game video's sound to play (instead of the last one's).
    Video(Receiver<Vec<f32>>),
    Wanted(Wanted),
    Presence(Presence),
    Quit,
}

struct Inner {
    tx: Option<Sender<Cmd>>,
    wanted: Wanted,
    presence: Presence,
}

pub struct Audio {
    inner: Mutex<Inner>,
    status: Arc<Mutex<Status>>,
    opener: fn() -> Box<dyn Opener>,
}

/// Per logic pass: what the controller settings and theme want, and where Lodestar stands.
/// Nothing is done while sounds and music are off.
pub fn sync_app(st: &crate::app::AppState, presence: Presence) {
    let c = &st.config.controller;
    let a = global();
    if !c.sounds_enabled(&st.controller_theme.file)
        && !st.music_enabled()
        && !c.video_sound
        && st.music_preview.is_none()
    {
        if a.running() {
            a.sync(&Wanted::default(), presence);
        }
        return;
    }
    let mut w = Wanted::from(c, &st.controller_theme, &st.paths.home, &st.own_music, &st.music_place);
    // Add music's preview plays in desktop mode only (its screen is there).
    w.preview = st.music_preview.clone().filter(|_| st.mode == crate::app::Mode::Desktop);
    a.sync(&w, presence);
}

/// Where game videos' sounds go: the app's mixer.
pub fn video_sink() -> super::video::sound::Sink {
    Arc::new(|rx| global().video_sound(rx))
}

/// The app's audio.
pub fn global() -> &'static Audio {
    static A: OnceLock<Audio> = OnceLock::new();
    A.get_or_init(|| Audio::with_opener(|| Box::new(SystemPlayer::new())))
}

impl Audio {
    pub fn with_opener(opener: fn() -> Box<dyn Opener>) -> Audio {
        Audio {
            inner: Mutex::new(Inner { tx: None, wanted: Wanted::default(), presence: Presence::Off }),
            status: Arc::default(),
            opener,
        }
    }

    /// Settle on `w` and where Lodestar stands. Starts / stops the helper thread; no-op when
    /// nothing changed.
    pub fn sync(&self, w: &Wanted, presence: Presence) {
        let mut g = self.inner.lock();
        if !w.any() {
            if let Some(tx) = g.tx.take() {
                let _ = tx.send(Cmd::Quit);
            }
            g.wanted = w.clone();
            return;
        }
        if g.tx.is_none() {
            let (tx, rx) = crossbeam_channel::unbounded();
            let (status, opener) = (self.status.clone(), self.opener);
            let ok = std::thread::Builder::new()
                .name("lodestar-audio".into())
                .spawn(move || run(rx, opener(), &status))
                .is_ok();
            if !ok {
                return;
            }
            let _ = tx.send(Cmd::Wanted(w.clone()));
            let _ = tx.send(Cmd::Presence(presence));
            g.tx = Some(tx);
            g.wanted = w.clone();
            g.presence = presence;
            return;
        }
        if g.wanted != *w {
            g.wanted = w.clone();
            if let Some(tx) = &g.tx {
                let _ = tx.send(Cmd::Wanted(w.clone()));
            }
        }
        if g.presence != presence {
            g.presence = presence;
            if let Some(tx) = &g.tx {
                let _ = tx.send(Cmd::Presence(presence));
            }
        }
    }

    /// A navigation sound (nothing unless sounds are on and Lodestar is in front).
    pub fn play(&self, s: Sound) {
        let g = self.inner.lock();
        if g.wanted.sounds
            && g.presence == Presence::Front
            && let Some(tx) = &g.tx
        {
            let _ = tx.send(Cmd::Play(s));
        }
    }

    /// A game video's sound, handed over by its decoder (`video::sound`) once it is to be
    /// heard. Dropped (and so never heard) unless "Game video sound" is on.
    pub fn video_sound(&self, rx: Receiver<Vec<f32>>) {
        let g = self.inner.lock();
        if g.wanted.video_sound
            && let Some(tx) = &g.tx
        {
            let _ = tx.send(Cmd::Video(rx));
        }
    }

    /// The helper thread is running.
    pub fn running(&self) -> bool {
        self.inner.lock().tx.is_some()
    }

    pub fn status(&self) -> Status {
        self.status.lock().clone()
    }
}

/// Sounds longer than this are cut (they are meant to be clicks).
const MAX_SOUND_SECS: f32 = 6.0;
/// Frames written per block (≈ 5 ms).
const BLOCK: usize = 256;
/// With sounds on but nothing played for this long, the player is closed (the desktop's sound
/// device may then sleep); the next press opens it again.
const IDLE_CLOSE_SECS: f64 = 600.0;

fn load_sounds(files: &[(Sound, PathBuf)]) -> HashMap<Sound, Arc<Vec<f32>>> {
    Sound::ALL
        .into_iter()
        .map(|s| {
            let theme = files.iter().find(|(k, _)| *k == s).and_then(|(_, p)| decode::decode_file(p, MAX_SOUND_SECS));
            (s, Arc::new(theme.unwrap_or_else(|| super::synth::sound(s))))
        })
        .collect()
}

/// Decode `path` on a helper thread into blocks of ≈ 0.1 s (a few blocks ahead).
fn start_track(path: PathBuf) -> Music {
    let (tx, rx) = crossbeam_channel::bounded::<Vec<f32>>(6);
    let _ = std::thread::Builder::new().name("lodestar-music".into()).spawn(move || {
        // SAFETY: gettid / setpriority take no pointers; this lowers only this thread.
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 10);
        }
        let Some(mut s) = decode::Stream::open(&path) else { return };
        let want = RATE as usize / 10 * 2;
        loop {
            let mut block = Vec::with_capacity(want + 8192);
            let mut more = true;
            while block.len() < want && more {
                more = s.next_block(&mut block);
            }
            if !block.is_empty() && tx.send(block).is_err() {
                return; // stopped
            }
            if !more {
                return;
            }
        }
    });
    Music::new(rx)
}

/// A small random number generator for shuffling (no crate needed).
struct Shuffle(u64);

impl Shuffle {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

struct Worker {
    mixer: Mixer,
    wanted: Wanted,
    presence: Presence,
    /// The sound files the mixer has loaded (None: not loaded yet).
    loaded: Option<Vec<(Sound, PathBuf)>>,
    last_sound: f64,
    /// The song the music plays (not a preview).
    playing: Option<PathBuf>,
    /// The music to play changed (another place's song): the song playing fades out first,
    /// unless the new music has it too.
    switching: bool,
}

impl Worker {
    /// Sounds and music are heard.
    fn front(&self) -> bool {
        self.presence == Presence::Front
    }

    /// The song playing waits, faded out, for Lodestar to come back in front. If the music
    /// changed to another place's meanwhile, coming back settles whether the song goes on.
    fn paused(&self) -> bool {
        self.presence == Presence::Away && self.wanted.music
    }

    /// False: quit.
    fn apply(&mut self, c: Cmd) -> bool {
        match c {
            Cmd::Quit => return false,
            Cmd::Video(rx) => {
                if self.wanted.video_sound {
                    self.mixer.video = Some(Music::new(rx));
                }
            }
            Cmd::Play(s) => {
                if self.front() && self.wanted.sounds {
                    self.mixer.play(s);
                    self.last_sound = super::clock();
                }
            }
            Cmd::Presence(p) => {
                self.presence = p;
                if p == Presence::Front {
                    // Open the player now, so the first press is heard at once.
                    self.last_sound = super::clock();
                }
                // Leaving the front lets a playing sound end (the launch sound of the game that
                // just started); only the music fades out (`run`).
            }
            Cmd::Wanted(w) => {
                if w.sounds && self.loaded.as_ref() != Some(&w.sound_files) {
                    self.mixer.set_sounds(load_sounds(&w.sound_files));
                    self.loaded = Some(w.sound_files.clone());
                }
                if w.sounds && !self.wanted.sounds {
                    self.last_sound = super::clock();
                }
                self.mixer.volume = gain_for(w.volume);
                self.mixer.video_volume = gain_for(w.video_volume);
                if !w.video_sound {
                    self.mixer.video = None;
                }
                if w.preview != self.wanted.preview {
                    self.mixer.music = None;
                    self.playing = None;
                    self.switching = false;
                } else if w.music_from != self.wanted.music_from {
                    if w.place_song || self.wanted.place_song {
                        self.switching = true;
                    } else {
                        // Another theme or music folder: its music at once, as always.
                        self.mixer.music = None;
                        self.playing = None;
                        self.switching = false;
                    }
                }
                self.wanted = w;
            }
        }
        true
    }
}

fn run(rx: Receiver<Cmd>, mut opener: Box<dyn Opener>, status: &Mutex<Status>) {
    let mut wk = Worker {
        mixer: Mixer::default(),
        wanted: Wanted::default(),
        presence: Presence::Off,
        loaded: None,
        last_sound: f64::NEG_INFINITY,
        playing: None,
        switching: false,
    };
    let mut out: Option<Box<dyn super::player::Output>> = None;
    let mut retry_at = 0.0f64;
    let mut opened_at = 0.0f64;
    let mut songs: Vec<PathBuf> = vec![];
    let mut songs_for: Option<Vec<PathBuf>> = None;
    let mut bad_tracks = 0usize;
    // The song previewed was started (it plays once).
    let mut previewed: Option<u64> = None;
    let mut rng = Shuffle(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64 | 1)
            .unwrap_or(0x9e37_79b9),
    );
    let mut buf = vec![0i16; BLOCK * 2];
    loop {
        // Commands first (a press is mixed into the very next block).
        loop {
            match rx.try_recv() {
                Ok(c) => {
                    if !wk.apply(c) {
                        return;
                    }
                }
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => return,
            }
        }
        // Music, or the song previewed instead.
        let preview = wk.wanted.preview.clone();
        let music_on = preview.is_some() || wk.front() && wk.wanted.music;
        wk.mixer.music_target = if music_on { 1.0 } else { 0.0 };
        if let Some((n, p)) = preview {
            if previewed != Some(n) {
                wk.mixer.music = Some(start_track(p));
                previewed = Some(n);
            }
            if wk.mixer.music.take_if(|m| m.ended).is_some() {
                status.lock().preview_ended = n;
            }
        } else {
            previewed = None;
        }
        if wk.wanted.preview.is_some() {
            // The preview alone.
        } else if music_on {
            if songs_for.as_ref() != Some(&wk.wanted.music_from) {
                songs = find_music(&wk.wanted.music_from);
                songs_for = Some(wk.wanted.music_from.clone());
                bad_tracks = 0;
                status.lock().songs = Some(songs.len());
                // The song playing goes on when the new music has it too.
                wk.switching &= !wk.playing.as_ref().is_some_and(|p| songs.contains(p));
            }
            if wk.switching {
                wk.mixer.music_target = 0.0;
                if wk.mixer.music.is_none() || wk.mixer.music_silent() {
                    wk.mixer.music = None;
                    wk.playing = None;
                    wk.switching = false;
                }
            }
            if let Some(m) = wk.mixer.music.take_if(|m| m.ended) {
                bad_tracks = if m.played == 0 { bad_tracks + 1 } else { 0 };
                wk.playing = None;
            }
            if wk.mixer.music.is_none() && !wk.switching && !songs.is_empty() && bad_tracks < songs.len().min(20) {
                let pick = songs[rng.next(songs.len())].clone();
                log::debug!("music: {}", pick.display());
                wk.mixer.music = Some(start_track(pick.clone()));
                let mut st = status.lock();
                st.song = Some(pick.clone());
                st.songs_started += 1;
                wk.playing = Some(pick);
            }
        } else if wk.mixer.music_silent() && !wk.paused() {
            // Faded out for good. A song paused instead keeps its decoder, which waits without
            // work once its few blocks ahead are full (the mixer takes nothing while silent).
            wk.mixer.music = None;
            wk.playing = None;
            wk.switching = false;
        }
        // A game video's sound only while Lodestar is in front (it fades out at once otherwise).
        wk.mixer.video_on = wk.front() && wk.wanted.video_sound;
        let recent = super::clock() - wk.last_sound < IDLE_CLOSE_SECS;
        let need = wk.mixer.busy() || wk.front() && (music_on && !songs.is_empty() || wk.wanted.sounds && recent);
        if !need {
            out = None;
            // A game video's sound may start any moment: looked for more often.
            let wait = if wk.mixer.video.is_some() && wk.mixer.video_on { 20 } else { 250 };
            match rx.recv_timeout(Duration::from_millis(wait)) {
                Ok(c) => {
                    if !wk.apply(c) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            continue;
        }
        if out.is_none() {
            if super::clock() < retry_at {
                wk.mixer.stop_sounds();
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(c) => {
                        if !wk.apply(c) {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                continue;
            }
            out = opener.open();
            opened_at = super::clock();
            let mut st = status.lock();
            st.player = opener.name();
            st.no_player = out.is_none();
            if out.is_none() {
                retry_at = super::clock() + 30.0;
                continue;
            }
        }
        wk.mixer.mix(&mut buf);
        if let Some(o) = &mut out
            && o.write(&buf).is_err()
        {
            out = None;
            if super::clock() - opened_at < 2.0 {
                // It never ran (doesn't take these arguments?): the next player, if any.
                opener.broken();
                retry_at = super::clock() + 0.5;
            } else {
                log::info!("sound: the player stopped; trying again shortly");
                retry_at = super::clock() + 3.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::player::Output;

    static WRITTEN: Mutex<Vec<i16>> = Mutex::new(Vec::new());
    static OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    struct Fake;
    impl Output for Fake {
        fn write(&mut self, pcm: &[i16]) -> std::io::Result<()> {
            WRITTEN.lock().extend_from_slice(pcm);
            std::thread::sleep(Duration::from_micros(500)); // a player paces the writes
            Ok(())
        }
    }
    struct FakeOpener;
    impl Opener for FakeOpener {
        fn name(&self) -> Option<&'static str> {
            Some("fake")
        }
        fn open(&mut self) -> Option<Box<dyn Output>> {
            OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Some(Box::new(Fake))
        }
    }

    fn wait(cond: impl Fn() -> bool) -> bool {
        let t0 = std::time::Instant::now();
        while t0.elapsed() < Duration::from_secs(5) {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn keys_round_trip() {
        for s in Sound::ALL {
            assert_eq!(Sound::from_key(s.key()), Some(s));
        }
        assert_eq!(Sound::from_key(" Scroll "), Some(Sound::Scroll));
        assert_eq!(Sound::from_key("bgsound"), None);
    }

    #[test]
    fn audio_end_to_end_with_a_fake_player() {
        let a = Audio::with_opener(|| Box::new(FakeOpener));
        // Off: no thread, presses do nothing.
        a.sync(&Wanted::default(), Presence::Front);
        a.play(Sound::Select);
        assert!(!a.running(), "no work while sounds and music are off");
        assert_eq!(OPENED.load(std::sync::atomic::Ordering::Relaxed), 0);
        // On but not in front: thread, no player.
        let w = Wanted { sounds: true, volume: 100, ..Default::default() };
        a.sync(&w, Presence::Off);
        assert!(a.running());
        a.play(Sound::Select);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(OPENED.load(std::sync::atomic::Ordering::Relaxed), 0, "no player while a game runs");
        // In front: a press is heard (the built-in select sound).
        a.sync(&w, Presence::Front);
        a.play(Sound::Select);
        assert!(wait(|| WRITTEN.lock().iter().any(|s| s.unsigned_abs() > 1000)), "the sound reached the player");
        assert_eq!(OPENED.load(std::sync::atomic::Ordering::Relaxed), 1, "one player, kept open");
        assert_eq!(a.status().player, Some("fake"));
        a.play(Sound::Scroll);
        a.play(Sound::Back);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(OPENED.load(std::sync::atomic::Ordering::Relaxed), 1, "presses don't start processes");
        // Off again: the thread ends.
        a.sync(&Wanted::default(), Presence::Front);
        assert!(!a.running());
    }

    /// A player of its own for the video sound test (the other test's counts run alongside).
    static V_WRITTEN: Mutex<Vec<i16>> = Mutex::new(Vec::new());
    static V_OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    struct VFake;
    impl Output for VFake {
        fn write(&mut self, pcm: &[i16]) -> std::io::Result<()> {
            V_WRITTEN.lock().extend_from_slice(pcm);
            std::thread::sleep(Duration::from_micros(500));
            Ok(())
        }
    }
    struct VFakeOpener;
    impl Opener for VFakeOpener {
        fn name(&self) -> Option<&'static str> {
            Some("fake")
        }
        fn open(&mut self) -> Option<Box<dyn Output>> {
            V_OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Some(Box::new(VFake))
        }
    }

    #[test]
    fn a_game_videos_sound_opens_the_player_only_when_on_and_heard() {
        let opened = || V_OPENED.load(std::sync::atomic::Ordering::Relaxed);
        let a = Audio::with_opener(|| Box::new(VFakeOpener));
        let stream = |blocks: usize| {
            let (tx, rx) = crossbeam_channel::unbounded();
            for _ in 0..blocks {
                tx.send(vec![0.5; 960]).unwrap();
            }
            (tx, rx)
        };
        // Off: handed-over sound goes nowhere, nothing runs.
        a.sync(&Wanted::default(), Presence::Front);
        let (_t, rx) = stream(5);
        a.video_sound(rx);
        assert!(!a.running());
        // On: the helper runs, but with nothing to hear no player is opened.
        let w = Wanted { video_sound: true, video_volume: 100, ..Default::default() };
        a.sync(&w, Presence::Front);
        assert!(a.running());
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(opened(), 0, "no player for a video not heard (or without sound)");
        // A video's sound handed over: the player opens and plays it.
        let (tx, rx) = stream(10);
        a.video_sound(rx);
        assert!(wait(|| V_WRITTEN.lock().iter().any(|s| *s > 8000)), "the video's sound reached the player");
        assert_eq!(opened(), 1);
        // Lodestar not in front (a game launched, another window): nothing more of it is heard.
        a.sync(&w, Presence::Off);
        std::thread::sleep(Duration::from_millis(250));
        V_WRITTEN.lock().clear();
        for _ in 0..10 {
            tx.send(vec![0.5; 960]).unwrap();
        }
        std::thread::sleep(Duration::from_millis(150));
        assert!(V_WRITTEN.lock().iter().all(|s| s.unsigned_abs() < 100), "silent while not in front");
        a.sync(&Wanted::default(), Presence::Front);
        assert!(!a.running());
    }

    static P_WRITTEN: Mutex<Vec<i16>> = Mutex::new(Vec::new());
    struct PFake;
    impl Output for PFake {
        fn write(&mut self, pcm: &[i16]) -> std::io::Result<()> {
            P_WRITTEN.lock().extend_from_slice(pcm);
            std::thread::sleep(Duration::from_micros(500));
            Ok(())
        }
    }
    struct PFakeOpener;
    impl Opener for PFakeOpener {
        fn name(&self) -> Option<&'static str> {
            Some("fake")
        }
        fn open(&mut self) -> Option<Box<dyn Output>> {
            Some(Box::new(PFake))
        }
    }

    #[test]
    fn a_song_previewed_plays_once_in_desktop_mode_and_stops_when_let_go() {
        let d = tempfile::tempdir().unwrap();
        let song = d.path().join("song.wav");
        decode::write_wav(&song, 48_000, 2, &[30000; 48_000 * 2 * 2]); // two seconds
        let a = Audio::with_opener(|| Box::new(PFakeOpener));
        // Not in front in controller mode (desktop mode), music off: the preview alone plays.
        let w = Wanted { volume: 100, preview: Some((7, song.clone())), ..Default::default() };
        a.sync(&w, Presence::Off);
        assert!(a.running());
        assert!(wait(|| P_WRITTEN.lock().iter().any(|s| *s > 2000)), "the song reached the player");
        assert!(wait(|| a.status().preview_ended == 7), "it plays to its end, once");
        // Played again (a new number): it starts over; let go before its end, it stops.
        P_WRITTEN.lock().clear();
        let w = Wanted { volume: 100, preview: Some((8, song)), ..Default::default() };
        a.sync(&w, Presence::Off);
        assert!(wait(|| P_WRITTEN.lock().iter().any(|s| *s > 2000)), "played again");
        a.sync(&Wanted::default(), Presence::Off);
        assert!(!a.running(), "the screen closed: the helper stops");
        assert_ne!(a.status().preview_ended, 8, "stopped before its end");
    }

    static S_WRITTEN: Mutex<Vec<i16>> = Mutex::new(Vec::new());
    struct SFake;
    impl Output for SFake {
        fn write(&mut self, pcm: &[i16]) -> std::io::Result<()> {
            S_WRITTEN.lock().extend_from_slice(pcm);
            std::thread::sleep(Duration::from_micros(500));
            Ok(())
        }
    }
    struct SFakeOpener;
    impl Opener for SFakeOpener {
        fn name(&self) -> Option<&'static str> {
            Some("fake")
        }
        fn open(&mut self) -> Option<Box<dyn Output>> {
            Some(Box::new(SFake))
        }
    }

    #[test]
    fn another_places_song_fades_in_and_a_shared_one_plays_on() {
        let d = tempfile::tempdir().unwrap();
        // Two long songs told apart by their samples: one high, one low.
        let (high, low) = (d.path().join("high.wav"), d.path().join("low.wav"));
        decode::write_wav(&high, 48_000, 2, &[30000; 48_000 * 2 * 20]);
        decode::write_wav(&low, 48_000, 2, &[-30000; 48_000 * 2 * 20]);
        let a = Audio::with_opener(|| Box::new(SFakeOpener));
        let music = |from: Vec<PathBuf>| Wanted {
            music: true,
            volume: 100,
            music_from: from,
            place_song: true,
            ..Default::default()
        };
        let written = |f: fn(&i16) -> bool| S_WRITTEN.lock().iter().any(f);
        a.sync(&music(vec![high.clone()]), Presence::Front);
        assert!(wait(|| written(|s| *s > 2000)), "the first place's song plays");
        assert_eq!((a.status().song, a.status().songs_started), (Some(high.clone()), 1));
        // The next place's music has that song too: it plays on, not started again.
        a.sync(&music(vec![high.clone(), low.clone()]), Presence::Front);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!((a.status().song, a.status().songs_started), (Some(high.clone()), 1), "plays on");
        // A place with another song: the first fades out, then the other comes in.
        S_WRITTEN.lock().clear();
        a.sync(&music(vec![low]), Presence::Front);
        assert!(wait(|| written(|s| *s < -2000)), "the other song plays");
        assert_eq!(a.status().song, Some(d.path().join("low.wav")));
        let v = S_WRITTEN.lock().clone();
        let first_low = v.iter().position(|s| *s < -2000).unwrap();
        assert!(v[..first_low].iter().any(|s| s.abs() < 500), "a fade between the two");
        a.sync(&Wanted::default(), Presence::Off);
    }

    static R_WRITTEN: Mutex<Vec<i16>> = Mutex::new(Vec::new());
    static R_OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    struct RFake;
    impl Output for RFake {
        fn write(&mut self, pcm: &[i16]) -> std::io::Result<()> {
            R_WRITTEN.lock().extend_from_slice(pcm);
            std::thread::sleep(Duration::from_millis(2));
            Ok(())
        }
    }
    struct RFakeOpener;
    impl Opener for RFakeOpener {
        fn name(&self) -> Option<&'static str> {
            Some("fake")
        }
        fn open(&mut self) -> Option<Box<dyn Output>> {
            R_OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Some(Box::new(RFake))
        }
    }

    #[test]
    fn music_waits_in_the_background_and_comes_back_where_it_was() {
        let d = tempfile::tempdir().unwrap();
        // Songs whose first half second is low and the rest high: what is heard tells whether
        // one started over.
        let (song, other) = (d.path().join("song.wav"), d.path().join("other.wav"));
        let mut pcm = vec![-30000i16; 48_000 * 2 / 2];
        pcm.resize(48_000 * 2 * 20, 30000);
        decode::write_wav(&song, 48_000, 2, &pcm);
        decode::write_wav(&other, 48_000, 2, &pcm);
        let a = Audio::with_opener(|| Box::new(RFakeOpener));
        let opened = || R_OPENED.load(std::sync::atomic::Ordering::Relaxed);
        let written = |f: fn(&i16) -> bool| R_WRITTEN.lock().iter().any(f);
        let started = || a.status().songs_started;
        let still = || {
            let n = R_WRITTEN.lock().len();
            std::thread::sleep(Duration::from_millis(150));
            R_WRITTEN.lock().len() == n
        };
        // Away and back: did the music come back, and from its start?
        let away_and_back = |w: &Wanted, meanwhile: Option<&Wanted>| {
            a.sync(w, Presence::Away);
            assert!(wait(still), "nothing more is written: the player is closed");
            let w = meanwhile.unwrap_or(w);
            a.sync(w, Presence::Away);
            std::thread::sleep(Duration::from_millis(300)); // the helper takes it while away
            R_WRITTEN.lock().clear();
            a.sync(w, Presence::Front);
            assert!(wait(|| written(|s| s.abs() > 2000)), "the music comes back");
            wait(|| written(|s| *s > 2000));
            written(|s| *s < -2000)
        };
        let music = |from: Vec<PathBuf>, place_song: bool| Wanted {
            music: true,
            volume: 100,
            music_from: from,
            place_song,
            ..Default::default()
        };
        let w = music(vec![song.clone()], false);
        a.sync(&w, Presence::Front);
        assert!(wait(|| written(|s| *s > 2000)), "past the song's start");
        // Another window in front, then back: the same song, from where it was.
        assert!(!away_and_back(&w, None), "it went on where it was instead of starting over");
        assert_eq!((a.status().song, started()), (Some(song.clone()), 1));
        assert_eq!(opened(), 2, "the player was opened again");
        // A place whose music has that song too, reached just before leaving: it goes on.
        let place = music(vec![song.clone(), other.clone()], true);
        assert!(!away_and_back(&w, Some(&place)), "the shared song went on");
        assert_eq!(started(), 1);
        // Other music chosen meanwhile: it starts anew.
        let w = music(vec![other.clone()], false);
        assert!(away_and_back(&place, Some(&w)), "the new music starts at its beginning");
        assert_eq!((a.status().song, started()), (Some(other), 2));
        // A game starts: the song ends; afterwards a song starts anew, as before.
        a.sync(&w, Presence::Off);
        assert!(wait(still));
        R_WRITTEN.lock().clear();
        a.sync(&w, Presence::Front);
        assert!(wait(|| written(|s| *s < -2000)), "started over after the game");
        assert_eq!(started(), 3);
        a.sync(&Wanted::default(), Presence::Off);
    }

    #[test]
    fn only_music_left_for_another_window_waits() {
        let mut wk = Worker {
            mixer: Mixer::default(),
            wanted: Wanted { music: true, ..Default::default() },
            presence: Presence::Away,
            loaded: None,
            last_sound: 0.0,
            playing: None,
            switching: false,
        };
        assert!(wk.paused());
        wk.switching = true;
        assert!(wk.paused(), "the music changed meanwhile: settled on coming back");
        wk.presence = Presence::Off;
        assert!(!wk.paused(), "a game or desktop mode ends it");
        wk.presence = Presence::Away;
        wk.wanted.music = false;
        assert!(!wk.paused(), "music turned off ends it");
    }

    #[test]
    fn only_a_places_song_fades_other_changes_cut_as_before() {
        let mut wk = Worker {
            mixer: Mixer::default(),
            wanted: Wanted::default(),
            presence: Presence::Front,
            loaded: None,
            last_sound: 0.0,
            playing: None,
            switching: false,
        };
        let (_tx, rx) = crossbeam_channel::bounded::<Vec<f32>>(1);
        let playing = |wk: &mut Worker| {
            wk.mixer.music = Some(Music::new(rx.clone()));
            wk.playing = Some(PathBuf::from("a.mp3"));
        };
        let to = |from: &str, place_song: bool| {
            Cmd::Wanted(Wanted { music: true, music_from: vec![PathBuf::from(from)], place_song, ..Default::default() })
        };
        // Another theme or music folder: cut at once.
        playing(&mut wk);
        wk.apply(to("theme", false));
        assert!(wk.mixer.music.is_none() && !wk.switching);
        // To a place's song, and from it: a fade.
        playing(&mut wk);
        wk.apply(to("game.mp3", true));
        assert!(wk.mixer.music.is_some() && wk.switching);
        wk.switching = false;
        wk.apply(to("theme", false));
        assert!(wk.mixer.music.is_some() && wk.switching);
    }

    #[test]
    fn theme_sounds_replace_the_built_in_ones() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("select.wav");
        decode::write_wav(&p, 48_000, 2, &[12000; 200]);
        let m = load_sounds(&[(Sound::Select, p)]);
        assert_eq!(m[&Sound::Select].len(), 200);
        assert!((m[&Sound::Select][0] - 12000.0 / 32768.0).abs() < 1e-3);
        assert_eq!(*m[&Sound::Back], super::super::synth::sound(Sound::Back), "the rest are built in");
        // An unreadable theme sound falls back too.
        let bad = d.path().join("bad.wav");
        std::fs::write(&bad, "x").unwrap();
        let m = load_sounds(&[(Sound::Scroll, bad)]);
        assert_eq!(*m[&Sound::Scroll], super::super::synth::sound(Sound::Scroll));
    }

    #[test]
    fn music_is_found_in_folders() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b/c/d/e")).unwrap();
        for f in ["x.mp3", "a/y.OGG", "a/b/z.flac", "a/b/c/d/e/too-deep.mp3", "a/cover.jpg", ".hidden/q.mp3"] {
            let p = d.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        let found = find_music(&[d.path().to_path_buf(), d.path().join("missing")]);
        let names: Vec<String> = found.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["z.flac", "y.OGG", "x.mp3"], "sorted by path, three folders deep, no hidden folders");
    }

    #[test]
    fn wanted_from_settings() {
        let d = tempfile::tempdir().unwrap();
        let mut c = crate::config::ControllerConfig::default();
        assert_eq!((c.nav_sounds, c.music), (crate::config::AudioMode::Auto, crate::config::AudioMode::Auto));
        let mut file = crate::theme::model::ThemeFile::default();
        file.sounds.insert("scroll".into(), "snd/scroll.wav".into());
        file.sounds.insert("bgsound".into(), "x.wav".into());
        file.music.push("music".into());
        // The cover and the notes sit in the music folder; only songs are listed.
        for f in ["snd/scroll.wav", "music/a.ogg", "music/cover.jpg", "music/notes.txt", "music/sub/b.ogg"] {
            crate::test_support::write_file(&d.path().join(f), b"x");
        }
        // A shared theme's music folder holding links out: the root, and a file elsewhere.
        let private = tempfile::tempdir().unwrap();
        crate::test_support::write_file(&private.path().join("secret.ogg"), b"x");
        std::os::unix::fs::symlink("/", d.path().join("music/root")).unwrap();
        std::os::unix::fs::symlink(private.path().join("secret.ogg"), d.path().join("music/out.ogg")).unwrap();
        let t =
            crate::theme::Theme::new("t", file, Some(crate::theme::paths::ThemeFolder::open(d.path().to_path_buf())));
        // Automatic: the theme brings sounds and music, so both play.
        let w = Wanted::from(&c, &t, Path::new("/home/u"), &Default::default(), &Default::default());
        assert!(w.sounds && w.music);
        let plain = crate::theme::Theme::new("p", Default::default(), None);
        assert!(
            !Wanted::from(&c, &plain, Path::new("/home/u"), &Default::default(), &Default::default()).any(),
            "no theme audio: silent"
        );
        c.nav_sounds = crate::config::AudioMode::Off;
        c.music = crate::config::AudioMode::Off;
        let w = Wanted::from(&c, &t, Path::new("/home/u"), &Default::default(), &Default::default());
        assert!(!w.any());
        assert_eq!(w.sound_files, vec![(Sound::Scroll, d.path().join("snd/scroll.wav"))]);
        let music =
            [d.path().join("music/a.ogg"), d.path().join("music/sub/b.ogg"), PathBuf::from("/home/u/ES-DE/music")];
        assert_eq!(w.music_from, music);
        c.music_folder = Some("/m".into());
        c.music = crate::config::AudioMode::On;
        let w = Wanted::from(&c, &t, Path::new("/home/u"), &Default::default(), &Default::default());
        assert_eq!(w.music_from, vec![PathBuf::from("/m")]);
        assert!(w.any());
    }
}
