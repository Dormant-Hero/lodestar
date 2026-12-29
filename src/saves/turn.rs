//! A restore, and a game that `lodestar --play` (a desktop shortcut) runs, are never at once: that is a program of its
//! own, which the Lodestar that restores knows nothing of. Both lock one file, a restore for itself alone, such games
//! together. The system lets go of a lock when its program ends, however that happens: what a crash leaves behind keeps
//! nothing from starting.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::time::{Duration, Instant};

/// Said when a restore has to wait for such a game.
pub const PLAYED: &str = "Close the game that was started from a shortcut first: saves are never restored while a game \
                          runs.";

/// Kept for as long as it lasts. (None in it: the file can't be locked here, and nothing is held up for that.)
#[derive(Debug)]
pub struct Turn(Option<File>);

impl Drop for Turn {
    fn drop(&mut self) {
        if let Some(f) = &self.0 {
            // (A program started just now may still have the file open too.)
            // SAFETY: flock on a file this owns.
            unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_UN) };
        }
    }
}

/// `dir`: `<data>/save-backups`. None: the other holds it.
fn take(dir: &Path, how: libc::c_int) -> Option<Turn> {
    let _ = std::fs::create_dir_all(dir);
    let file = File::options().create(true).truncate(false).write(true).open(dir.join("turn"));
    let Ok(f) = file else { return Some(Turn(None)) };
    // SAFETY: flock on a file this owns.
    if unsafe { libc::flock(f.as_raw_fd(), how | libc::LOCK_NB) } == 0 {
        return Some(Turn(Some(f)));
    }
    let held = std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock;
    (!held).then_some(Turn(None))
}

/// For a restore. None: such a game runs.
pub fn restoring(dir: &Path) -> Option<Turn> {
    take(dir, libc::LOCK_EX)
}

/// For such a game, once no restore is under way; `waits` is called when it has to wait. None: one still is after `most`.
pub fn playing(dir: &Path, most: Duration, waits: impl FnOnce()) -> Option<Turn> {
    let start = Instant::now();
    let mut waits = Some(waits);
    loop {
        if let Some(turn) = take(dir, libc::LOCK_SH) {
            return Some(turn);
        }
        if let Some(say) = waits.take() {
            say();
        }
        if start.elapsed() >= most {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restore_and_a_game_from_a_shortcut_take_turns() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("save-backups");
        let short = Duration::from_millis(120);
        let play = |said: &mut bool| playing(&dir, short, || *said = true);
        // Games keep no other from starting, but a restore.
        let mut said = false;
        let games = [play(&mut said), play(&mut said)];
        assert!(games.iter().all(Option::is_some) && !said);
        assert!(restoring(&dir).is_none());
        drop(games);
        let restore = restoring(&dir).expect("they ended");
        assert!(play(&mut said).is_none() && said);
        // It starts by itself once the restore is done.
        let ends = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(restore);
        });
        assert!(playing(&dir, Duration::from_secs(20), || {}).is_some());
        ends.join().unwrap();
        // What a crash leaves behind holds nothing.
        std::fs::write(dir.join("restore-journal.json"), b"{}").unwrap();
        assert!(dir.join("turn").is_file() && play(&mut false).is_some() && restoring(&dir).is_some());
        // Nor does a folder that can't be used.
        std::fs::write(t.path().join("file"), b"").unwrap();
        assert!(playing(&t.path().join("file"), short, || {}).is_some());
    }
}
