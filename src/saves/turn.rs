//! A restore, and a game that `lodestar --play` (a desktop shortcut) runs, are never at once: that is a program of its
//! own, which the Lodestar that restores knows nothing of. Both lock one file, a restore for itself alone, such games
//! together. The system lets go of a lock when its program ends, however that happens: what a crash leaves behind keeps
//! nothing from starting.
//!
//! A restore may hang before it replaced anything, as when the drive of the backup folder doesn't answer. So it locks a
//! second file right before the first one it replaces. A start that has waited [`LONG`] takes that one instead, and
//! goes ahead: then nothing is replaced.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Said when a restore has to wait for such a game.
pub const PLAYED: &str = "Close the game that was started from a shortcut first: saves are never restored while a game \
                          runs.";

/// Said when a start didn't wait any longer.
pub const TOO_LONG: &str = "A game was started before any file was replaced. Once it is closed, try again.";

/// A start waits this long for a restore that hasn't replaced anything yet.
pub const LONG: Duration = Duration::from_secs(120);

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

const TURN: &str = "turn";
const FILES: &str = "turn-files";

/// `dir`: `<data>/save-backups`. None: the other holds it.
fn take(dir: &Path, name: &str, how: libc::c_int) -> Option<Turn> {
    let _ = std::fs::create_dir_all(dir);
    let file = File::options().create(true).truncate(false).write(true).open(dir.join(name));
    let Ok(f) = file else { return Some(Turn(None)) };
    // SAFETY: flock on a file this owns.
    if unsafe { libc::flock(f.as_raw_fd(), how | libc::LOCK_NB) } == 0 {
        return Some(Turn(Some(f)));
    }
    let held = std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock;
    (!held).then_some(Turn(None))
}

/// Such a game runs, also one that went ahead (or a restore is under way).
pub fn a_game_plays(dir: &Path) -> bool {
    [TURN, FILES].iter().any(|name| take(dir, name, libc::LOCK_EX).is_none())
}

/// How often a start went ahead so far: the length of the file, as that stays.
fn ahead(dir: &Path) -> u64 {
    std::fs::metadata(dir.join(FILES)).map_or(0, |m| m.len())
}

/// Whoever only looks holds a file for no longer than that.
fn patient(take: impl Fn() -> Option<Turn>) -> Option<Turn> {
    (0..5).find_map(|n| {
        std::thread::sleep(Duration::from_millis(if n == 0 { 0 } else { 20 }));
        take()
    })
}

/// A restore, for as long as it lasts.
#[derive(Debug)]
pub struct Restore {
    dir: PathBuf,
    ahead: u64,
    _turn: Turn,
}

/// None: such a game runs.
pub fn restoring(dir: &Path) -> Option<Restore> {
    let _turn = patient(|| take(dir, TURN, libc::LOCK_EX))?;
    Some(Restore { dir: dir.to_path_buf(), ahead: ahead(dir), _turn })
}

impl Restore {
    /// From right before the first file it replaces until all are in their place. None: a start went ahead of it, also
    /// when that game has ended by now.
    pub fn replaces(&self) -> Option<Turn> {
        patient(|| take(&self.dir, FILES, libc::LOCK_EX)).filter(|_| ahead(&self.dir) == self.ahead)
    }
}

/// For a start that has waited long: the restore under way replaces nothing any more, and no other does until this is
/// dropped. None: one replaces files right now.
pub fn going_ahead(dir: &Path) -> Option<Turn> {
    let turn = take(dir, FILES, libc::LOCK_SH)?;
    turn.0.as_ref()?.set_len(ahead(dir) + 1).ok()?;
    Some(turn)
}

/// For such a game, once no restore is under way; `waits` is called when it has to wait. After `most` it goes ahead,
/// unless files are being replaced. None: they still are after as long again.
pub fn playing(dir: &Path, most: Duration, waits: impl FnOnce()) -> Option<Turn> {
    let start = Instant::now();
    let mut waits = Some(waits);
    loop {
        if let Some(turn) = take(dir, TURN, libc::LOCK_SH) {
            return Some(turn);
        }
        if let Some(say) = waits.take() {
            say();
        }
        if start.elapsed() >= most
            && let Some(turn) = going_ahead(dir)
        {
            return Some(turn);
        }
        if start.elapsed() >= most * 2 {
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
        let files = restore.replaces().expect("nothing went ahead");
        assert!(play(&mut said).is_none() && said);
        drop(files);
        // One that hasn't replaced anything after a while doesn't any more.
        let ahead = play(&mut said).expect("it goes ahead");
        assert!(restore.replaces().is_none());
        // Nor once that game has ended: it may have saved. The next one does.
        drop(ahead);
        assert!(restore.replaces().is_none());
        drop(restore);
        let restore = restoring(&dir).unwrap();
        assert!(restore.replaces().is_some());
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
