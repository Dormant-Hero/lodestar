//! AppState side of the games' own videos (`Art::video`, art/video.rs).
//!
//! CONTRACT (the desktop UI calls these):
//!   st.add_videos(Vec<(GameId, PathBuf)>)   bring files in on a background thread, one batch
//!   st.set_video(id, Option<PathBuf>)       set / remove (None) a game's video now
//!   st.videos.importing(id) -> bool         a file for this game is on its way
//!   st.videos.take_finished() -> Option<VideoBatch>   a batch is done (the UI says so, with Undo
//!                                           when it only gave games their first video)
//!   AppState::poll_videos()                 called from poll_background each frame
//!
//! Copying a large file across drives can take a while, so every import runs on the
//! `video-import` thread; the library changes only when a file is in place. Files Lodestar made
//! for a game's earlier video are deleted when it is replaced or removed, never the user's own.

use crate::app::AppState;
use crate::model::GameId;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::HashMap;
use std::path::PathBuf;

/// What one batch of imports did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoBatch {
    /// Games that got a video: the game, whether it had one before, and the new file.
    pub added: Vec<(GameId, bool, PathBuf)>,
    /// "<file>: <why>" for each file that couldn't be used.
    pub failed: Vec<String>,
}

impl VideoBatch {
    /// Every game got its first video: Undo can take them all off again.
    pub fn only_new(&self) -> bool {
        !self.added.is_empty() && self.added.iter().all(|(_, had, _)| !had)
    }
}

enum Msg {
    /// An import finished: the game, the import's turn (see `VideoImports::latest`), the file.
    Done(GameId, u64, Result<PathBuf, String>),
    BatchEnd,
}

pub struct VideoImports {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// Every import and every change the user makes to a game's video takes a turn; a game's
    /// newest turn is kept here. An import that finishes after a newer turn (another file chosen
    /// meanwhile, or the video removed) is dropped with its file, so the user's last choice wins,
    /// whichever copy ends first.
    latest: HashMap<GameId, u64>,
    turn: u64,
    /// Games whose newest turn is an import still on its way.
    pending: HashMap<GameId, u64>,
    /// Batches started and not finished yet (each ends with `Msg::BatchEnd`).
    running: usize,
    current: VideoBatch,
    finished: Option<VideoBatch>,
}

impl Default for VideoImports {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        VideoImports {
            tx,
            rx,
            latest: HashMap::new(),
            turn: 0,
            pending: HashMap::new(),
            running: 0,
            current: VideoBatch::default(),
            finished: None,
        }
    }
}

impl VideoImports {
    pub fn importing(&self, id: GameId) -> bool {
        self.pending.contains_key(&id)
    }

    pub fn take_finished(&mut self) -> Option<VideoBatch> {
        self.finished.take()
    }

    /// A new turn for `id`; earlier imports for it no longer count.
    fn next_turn(&mut self, id: GameId) -> u64 {
        self.turn += 1;
        self.latest.insert(id, self.turn);
        self.pending.remove(&id);
        self.turn
    }
}

impl AppState {
    /// Set (`Some`) or remove (`None`) a game's video now. A file Lodestar made for its earlier
    /// video goes, and an import for it still on its way is dropped when it ends.
    pub fn set_video(&mut self, id: GameId, path: Option<PathBuf>) {
        self.videos.next_turn(id);
        self.store_video(id, path);
    }

    fn store_video(&mut self, id: GameId, path: Option<PathBuf>) {
        if let Err(e) = self.db.set_user_art_slot(id, |a| a.video = path.clone()) {
            self.notify_error(format!("Couldn't save the video: {e:#}"));
            return;
        }
        crate::art::video::remove_others(self.art.art_dir(), id, path.as_deref());
        if let Ok(Some(g)) = self.db.get(id) {
            self.library.update(id, |old| *old = g);
        }
    }

    /// Bring each file into Lodestar's art folder for its game, in the background; a game's
    /// video changes once its file is in place. Several files for one game: the one listed
    /// last wins.
    pub fn add_videos(&mut self, files: Vec<(GameId, PathBuf)>) {
        if files.is_empty() {
            return;
        }
        let art_dir = self.art.art_dir().to_path_buf();
        let tx = self.videos.tx.clone();
        let ctx = self.ctx().clone();
        let files: Vec<(GameId, u64, PathBuf)> = files
            .into_iter()
            .map(|(id, p)| {
                let turn = self.videos.next_turn(id);
                self.videos.pending.insert(id, turn);
                (id, turn, p)
            })
            .collect();
        let turns: Vec<(GameId, u64)> = files.iter().map(|(id, t, _)| (*id, *t)).collect();
        self.videos.running += 1;
        let spawned = std::thread::Builder::new().name("video-import".into()).spawn(move || {
            for (id, turn, src) in files {
                let r = crate::art::video::import(&art_dir, id, &src).map_err(|e| format!("{e:#}"));
                let _ = tx.send(Msg::Done(id, turn, r));
                ctx.request_repaint();
            }
            let _ = tx.send(Msg::BatchEnd);
            ctx.request_repaint();
        });
        if let Err(e) = spawned {
            self.videos.running -= 1;
            for (id, turn) in turns {
                if self.videos.pending.get(&id) == Some(&turn) {
                    self.videos.pending.remove(&id);
                }
            }
            self.notify_error(format!("Couldn't start adding the videos: {e}"));
        }
    }

    pub(crate) fn poll_videos(&mut self) {
        while let Ok(msg) = self.videos.rx.try_recv() {
            match msg {
                Msg::Done(id, turn, r) => {
                    if self.videos.pending.get(&id) == Some(&turn) {
                        self.videos.pending.remove(&id);
                    }
                    let newest = self.videos.latest.get(&id) == Some(&turn);
                    match r {
                        Ok(path) => self.video_arrived(id, newest, path),
                        Err(e) if newest => self.videos.current.failed.push(e),
                        Err(_) => {}
                    }
                }
                Msg::BatchEnd => {
                    self.videos.running = self.videos.running.saturating_sub(1);
                    if self.videos.running == 0 {
                        let batch = std::mem::take(&mut self.videos.current);
                        for e in &batch.failed {
                            self.notify_error(format!("Couldn't add a video: {e}"));
                        }
                        self.videos.finished = Some(batch);
                    }
                }
            }
        }
    }

    fn video_arrived(&mut self, id: GameId, newest: bool, path: PathBuf) {
        // Only the user's own video counts: a store clip isn't one to bring back on Undo.
        let had = self.library.get(id).map(|g| self.own_video(g).cloned());
        let Some(had) = had.clone().filter(|_| newest) else {
            // The game left the library, or something newer was chosen for it: the new file
            // goes (only one Lodestar made, never the game's current video).
            let current = had.flatten().is_some_and(|v| v == path);
            if !current && crate::art::video::is_user_video(self.art.art_dir(), id, &path) {
                let _ = std::fs::remove_file(&path);
            }
            return;
        };
        let had = had.is_some() || self.videos.current.added.iter().any(|(g, _, _)| *g == id);
        self.store_video(id, Some(path.clone()));
        self.videos.current.added.retain(|(g, _, _)| *g != id);
        self.videos.current.added.push((id, had, path));
    }

    /// "Video added to Halo" / "Added 21 videos".
    pub fn video_batch_text(&self, b: &VideoBatch) -> Option<String> {
        match b.added.as_slice() {
            [] => None,
            [(id, had, _)] => {
                let name = self.library.get(*id).map(|g| g.display_name()).unwrap_or("the game");
                Some(if *had {
                    format!("Replaced the video of “{name}”")
                } else {
                    format!("Video added to “{name}”")
                })
            }
            more => Some(format!("Added {} videos", more.len())),
        }
    }
}

/// What "Download store clips now" says.
pub fn store_clips_queued_text(n: usize) -> String {
    match n {
        0 => "No Steam game is waiting for a store clip".into(),
        1 => "Downloading a store clip for 1 game".into(),
        n => format!("Downloading store clips for {n} games"),
    }
}

// Store clips (`metadata::store_clip`): a short clip from a Steam game's store page as its
// video, while Settings → Metadata → store clips is on. Kept as the game's fetched art, so the
// user's own video always wins over one.
impl AppState {
    /// The game's own video: the user's, not a store clip downloaded for it.
    pub fn own_video<'a>(&self, g: &'a crate::model::Game) -> Option<&'a PathBuf> {
        g.art.video.as_ref().filter(|v| !crate::art::video::is_store_clip(self.art.art_dir(), v))
    }

    /// How many games show a store clip as their video.
    pub fn store_clip_count(&self) -> usize {
        let dir = self.art.art_dir();
        self.library
            .games
            .iter()
            .filter(|g| g.art.video.as_deref().is_some_and(|v| crate::art::video::is_store_clip(dir, v)))
            .count()
    }

    /// Store clips on: every Steam game without a video of its own that wasn't asked yet gets
    /// its clip in the background (each game once; the list is kept in the DB).
    pub(crate) fn queue_store_clips(&mut self) {
        if !self.config.metadata.store_clips {
            return;
        }
        let games = self.clip_backfill.games_to_ask(&self.db, (), &self.library.games, false);
        for g in games {
            if self.own_video(g).is_none() {
                self.metadata.request_store_clip(g);
            }
        }
    }

    /// "Download store clips now": every Steam game without a video of its own is asked at
    /// once, also those asked before (one whose clip failed lately still waits its turn, and one
    /// with a clip gets the preferred kind if it has the other). Returns how many games are
    /// without any video and were queued: those with a clip are only checked.
    pub fn download_store_clips_now(&mut self) -> usize {
        if !self.config.metadata.store_clips {
            return 0;
        }
        let mut n = 0;
        for g in self.library.games.iter().filter(|g| !g.hidden && self.own_video(g).is_none()) {
            if self.metadata.request_store_clip(g) && g.art.video.is_none() {
                n += 1;
            }
        }
        n
    }

    /// A store clip download ended: the game's fetched video is the clip (unless store clips
    /// were switched off meanwhile), and the game isn't asked again.
    pub(crate) fn store_clip_arrived(&mut self, id: GameId, clip: Option<PathBuf>) {
        self.clip_backfill.mark_done(&self.db, id);
        let Some(clip) = clip.filter(|_| self.config.metadata.store_clips) else { return };
        if let Err(e) = self.db.set_fetched_video(id, Some(&clip)) {
            log::warn!("store clip: saving: {e:#}");
            return;
        }
        if let Ok(Some(g)) = self.db.get(id) {
            self.library.update(id, |old| *old = g);
        }
    }

    /// Store clips are off: the clips go, files and the games' fetched videos, and the list of
    /// games asked starts over (switched on again, every game is asked again). Nothing to do
    /// when there are none.
    pub(crate) fn store_clips_switched(&mut self) {
        let dir = crate::art::video::clips_dir(self.art.art_dir());
        if self.config.metadata.store_clips {
            return;
        }
        if !dir.exists() {
            // Switched on again later, every game not asked yet is queued again.
            self.clip_backfill.requeue();
            return;
        }
        match self.db.fetched_videos() {
            Ok(videos) => {
                for (id, v) in videos {
                    if crate::art::video::is_store_clip(self.art.art_dir(), &v)
                        && self.db.set_fetched_video(id, None).is_ok()
                        && let Ok(Some(g)) = self.db.get(id)
                    {
                        self.library.update(id, |old| *old = g);
                    }
                }
            }
            Err(e) => {
                log::warn!("store clips: reading the library: {e:#}");
                return;
            }
        }
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            log::warn!("store clips: removing {}: {e}", dir.display());
        }
        self.clip_backfill.forget(&self.db);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_is_only_offered_when_every_game_got_its_first_video() {
        let mut b = VideoBatch::default();
        assert!(!b.only_new(), "nothing added");
        b.added.push((1, false, "/a".into()));
        b.added.push((2, false, "/b".into()));
        assert!(b.only_new());
        b.added.push((3, true, "/c".into()));
        assert!(!b.only_new(), "a replaced video can't be put back");
    }

    fn videos_of(st: &AppState, id: GameId) -> Vec<PathBuf> {
        let dir = crate::art::user_art_dir(st.art.art_dir(), id);
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v
    }

    #[test]
    fn the_last_file_chosen_wins_and_a_removed_video_stays_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = st.add_game(crate::edit_app::NewGame { name: "G".into(), ..Default::default() }).unwrap();
        let a = dir.path().join("a.mp4");
        let b = dir.path().join("b.mp4");
        std::fs::write(&a, b"\0\0\0\x20ftypisomA").unwrap();
        std::fs::write(&b, b"\0\0\0\x20ftypisomB").unwrap();
        let done = |s: &AppState| s.videos.running == 0;
        // Two imports at once, each on its own thread: whichever ends last, B was chosen last.
        st.add_videos(vec![(id, a.clone())]);
        st.add_videos(vec![(id, b.clone())]);
        assert!(st.videos.importing(id));
        assert!(st.poll_until(std::time::Duration::from_secs(10), done));
        assert!(!st.videos.importing(id));
        let v = st.library.get(id).unwrap().art.video.clone().expect("a video");
        assert_eq!(std::fs::read(&v).unwrap(), b"\0\0\0\x20ftypisomB");
        assert_eq!(videos_of(&st, id), vec![v.clone()], "A's copy is gone, nothing else left");
        let batch = st.videos.take_finished().unwrap();
        assert_eq!(batch.added, vec![(id, false, v.clone())]);
        // Removed while another file is on its way: it stays removed when that file arrives.
        st.add_videos(vec![(id, a.clone())]);
        st.set_video(id, None);
        assert!(!st.videos.importing(id));
        assert!(st.poll_until(std::time::Duration::from_secs(10), done));
        assert_eq!(st.library.get(id).unwrap().art.video, None);
        assert!(videos_of(&st, id).is_empty());
        assert!(a.exists() && b.exists(), "the user's own files are never touched");
    }

    /// A store clip is the game's video until the user gives it one, never counts as theirs,
    /// and goes (file and all) when store clips are switched off.
    #[test]
    fn a_store_clip_is_a_video_but_never_the_users_own() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = st.add_game(crate::edit_app::NewGame { name: "G".into(), ..Default::default() }).unwrap();
        let clips = crate::art::video::clips_dir(st.art.art_dir());
        std::fs::create_dir_all(&clips).unwrap();
        let clip = clips.join("steam-1.mp4");
        std::fs::write(&clip, b"\0\0\0\x20ftypisomC").unwrap();
        // Switched off meanwhile: not kept.
        st.store_clip_arrived(id, Some(clip.clone()));
        assert_eq!(st.library.get(id).unwrap().art.video, None);
        st.config.metadata.store_clips = true;
        st.store_clip_arrived(id, Some(clip.clone()));
        let g = st.library.get(id).unwrap();
        assert_eq!(g.art.video.as_ref(), Some(&clip));
        assert_eq!(st.own_video(g), None);
        assert_eq!(st.store_clip_count(), 1);
        // The user's video wins, and Undo takes it off again: the clip comes back.
        let own = dir.path().join("own.mp4");
        std::fs::write(&own, b"\0\0\0\x20ftypisomO").unwrap();
        st.add_videos(vec![(id, own.clone())]);
        assert!(st.poll_until(std::time::Duration::from_secs(10), |s| s.videos.running == 0));
        let batch = st.videos.take_finished().unwrap();
        assert!(batch.only_new(), "it had no video of its own: Undo is offered");
        let g = st.library.get(id).unwrap();
        assert!(st.own_video(g).is_some() && g.art.video.as_ref() != Some(&clip));
        st.set_video(id, None);
        assert_eq!(st.library.get(id).unwrap().art.video.as_ref(), Some(&clip));
        // Off: the clips go, and the game shows its pictures again.
        st.config.metadata.store_clips = false;
        st.store_clips_switched();
        assert_eq!(st.library.get(id).unwrap().art.video, None);
        assert!(!clips.exists());
        assert!(own.exists(), "the user's own files are never touched");
    }
}
