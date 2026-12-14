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
use std::collections::BTreeSet;
use std::path::PathBuf;

/// What one batch of imports did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoBatch {
    /// Games that got a video, and whether they had one before.
    pub added: Vec<(GameId, bool)>,
    /// "<file>: <why>" for each file that couldn't be used.
    pub failed: Vec<String>,
}

impl VideoBatch {
    /// Every game got its first video: Undo can take them all off again.
    pub fn only_new(&self) -> bool {
        !self.added.is_empty() && self.added.iter().all(|(_, had)| !had)
    }
}

enum Msg {
    Done(GameId, Result<PathBuf, String>),
    BatchEnd,
}

pub struct VideoImports {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pending: BTreeSet<GameId>,
    /// Batches started and not finished yet (each ends with `Msg::BatchEnd`).
    running: usize,
    current: VideoBatch,
    finished: Option<VideoBatch>,
}

impl Default for VideoImports {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        VideoImports { tx, rx, pending: BTreeSet::new(), running: 0, current: VideoBatch::default(), finished: None }
    }
}

impl VideoImports {
    pub fn importing(&self, id: GameId) -> bool {
        self.pending.contains(&id)
    }

    pub fn take_finished(&mut self) -> Option<VideoBatch> {
        self.finished.take()
    }
}

impl AppState {
    /// Set (`Some`) or remove (`None`) a game's video. A file Lodestar made for its earlier
    /// video goes.
    pub fn set_video(&mut self, id: GameId, path: Option<PathBuf>) {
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
    /// video changes once its file is in place. Several files for one game: the last wins.
    pub fn add_videos(&mut self, files: Vec<(GameId, PathBuf)>) {
        if files.is_empty() {
            return;
        }
        let art_dir = self.art.art_dir().to_path_buf();
        let tx = self.videos.tx.clone();
        let ctx = self.ctx().clone();
        self.videos.pending.extend(files.iter().map(|(id, _)| *id));
        self.videos.running += 1;
        let spawned = std::thread::Builder::new().name("video-import".into()).spawn(move || {
            for (id, src) in files {
                let r = crate::art::video::import(&art_dir, id, &src).map_err(|e| format!("{e:#}"));
                let _ = tx.send(Msg::Done(id, r));
                ctx.request_repaint();
            }
            let _ = tx.send(Msg::BatchEnd);
            ctx.request_repaint();
        });
        if let Err(e) = spawned {
            self.videos.running -= 1;
            self.videos.pending.clear();
            self.notify_error(format!("Couldn't start adding the videos: {e}"));
        }
    }

    pub(crate) fn poll_videos(&mut self) {
        while let Ok(msg) = self.videos.rx.try_recv() {
            match msg {
                Msg::Done(id, Ok(path)) => {
                    let Some(had) = self.library.get(id).map(|g| g.art.video.is_some()) else {
                        // The game left the library meanwhile: its file goes with it.
                        let _ = std::fs::remove_file(&path);
                        continue;
                    };
                    self.set_video(id, Some(path));
                    let had = had || self.videos.current.added.iter().any(|(g, _)| *g == id);
                    self.videos.current.added.retain(|(g, _)| *g != id);
                    self.videos.current.added.push((id, had));
                }
                Msg::Done(_, Err(e)) => self.videos.current.failed.push(e),
                Msg::BatchEnd => {
                    self.videos.running = self.videos.running.saturating_sub(1);
                    if self.videos.running == 0 {
                        self.videos.pending.clear();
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

    /// "Video added to Halo" / "Added 21 videos".
    pub fn video_batch_text(&self, b: &VideoBatch) -> Option<String> {
        match b.added.as_slice() {
            [] => None,
            [(id, had)] => {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_is_only_offered_when_every_game_got_its_first_video() {
        let mut b = VideoBatch::default();
        assert!(!b.only_new(), "nothing added");
        b.added.push((1, false));
        b.added.push((2, false));
        assert!(b.only_new());
        b.added.push((3, true));
        assert!(!b.only_new(), "a replaced video can't be put back");
    }
}
