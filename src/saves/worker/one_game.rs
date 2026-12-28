//! One game's saves out of a memory card's backup, every other game on the card left as it is ([`Job::OneGame`]).
//!
//! A new card is made in memory of the one here and the backup's (`ps2card::put`), and proven to be right by code
//! that shares nothing with that (`ps2card::proof`). Only then it is written, into a backup of its own in
//! Lodestar's data folder, and that is restored as any other (`restore`): the card here is backed up first, and
//! replaced whole or not at all. Before both, the card has to be the very one the new card was made of.

use super::*;
use crate::saves::emu::ps2card::{self, proof, put};
use crate::saves::emu::{card, guard};

/// A game to put back on a card.
#[derive(Clone, Debug)]
pub struct Ask {
    /// The card.
    pub card: GameInfo,
    /// A backup of it.
    pub backup: PathBuf,
    /// The game, and its folders on the card in that backup.
    pub name: String,
    pub folders: Vec<String>,
}

const WHOLE: &str = "The whole card can still be restored.";
/// How the folder in Lodestar's own is called where the new card waits, a moment only.
const MADE: &str = "one-game-";
const MADE_BACKUP: &str = "card.zip";

#[cfg(test)]
thread_local! {
    /// What a test does right before and right after each look at the card and the backup folder, and once the
    /// new card is in place.
    static AT_LOOKS: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) };
    /// The new card comes out wrong.
    static SPOILT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn at_look() {
    AT_LOOKS.with_borrow_mut(|f| f.as_mut().map(|f| f()));
}

/// The files the new card is in until it is in place, for nobody else to read. They go when this does.
struct Made {
    dir: PathBuf,
    /// An interrupted restore was waiting already.
    waits: bool,
    journal_dir: PathBuf,
}

fn waits(journal_dir: &Path) -> bool {
    restore::unfinished(journal_dir, &HashSet::new())
}

impl Made {
    fn new(journal_dir: &Path) -> std::io::Result<Made> {
        let dir = journal_dir.join(format!("{MADE}{}-{}", std::process::id(), now()));
        let made = Made { dir, waits: waits(journal_dir), journal_dir: journal_dir.to_path_buf() };
        std::fs::create_dir_all(journal_dir)?;
        let private =
            |d: &Path| std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(d);
        private(&made.dir)?;
        private(&made.card())?;
        Ok(made)
    }

    fn card(&self) -> PathBuf {
        self.dir.join("card")
    }

    /// `bytes` as the file `name` in there, with `mode` for when it is in place. (Until then the folder keeps
    /// others out.)
    fn write(&self, name: &std::ffi::OsStr, bytes: &[u8], mode: u32) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let at = self.card().join(name);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(at)?;
        f.write_all(bytes)?;
        f.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // (Not when this restore is still to be finished.)
        if self.waits || !waits(&self.journal_dir) {
            remove(&self.dir);
        }
    }
}

/// Only what is made here, by name: a card and a backup.
fn remove(dir: &Path) {
    let card = dir.join("card");
    let zip = dir.join(MADE_BACKUP);
    let cards = std::fs::read_dir(&card).into_iter().flatten().flatten().map(|e| e.path());
    for f in cards.chain([archive::part_path(&zip), zip]) {
        let _ = std::fs::remove_file(f);
    }
    let _ = std::fs::remove_dir(card);
    let _ = std::fs::remove_dir(dir);
}

/// What was left by one that was cut off, unless a restore is still to be finished. (With the lock held: no
/// other Lodestar is at it.)
pub(super) fn clean(journal_dir: &Path) {
    let all = std::fs::read_dir(journal_dir).into_iter().flatten().flatten();
    let left: Vec<PathBuf> =
        all.filter(|e| e.file_name().to_string_lossy().starts_with(MADE)).map(|e| e.path()).collect();
    if !left.is_empty() && !waits(journal_dir) {
        left.iter().for_each(|d| remove(d));
    }
}

pub(super) fn answer(
    ctx: &Ctx,
    m: Option<&Manifest>,
    ask: &Ask,
    running: &Mutex<HashSet<GameId>>,
    send: &dyn Fn(Done),
) {
    // (Before it: also one cut off in the middle counts.)
    ctx.note_by_hand(&ask.card.game, now());
    let result = put_back(ctx, ask, running);
    // The limits never take this backup, nor the undo.
    let undo = result.as_ref().ok().and_then(|r| r.undo.clone());
    let stay: Vec<PathBuf> = undo.into_iter().chain([ask.backup.clone()]).collect();
    if result.is_ok() {
        ctx.remember_restored(&ask.card.game, &ask.backup);
    }
    let tidy = ctx.tidy(m, &stay);
    let id = ask.card.id;
    send(Done::Restored { id, name: ask.name.clone(), result, added: vec![], start_first: false, tidy });
    let view = look(&ask.card, &ctx.env(), m, &ctx.folder, true);
    send(Done::Looked { id, view, asked: false });
}

/// The bytes of the card at `file`.
fn read(file: &Path) -> Result<Vec<u8>, String> {
    let missing = || "The card isn't on this computer now, so there is nothing to put one game on.".to_string();
    if let Err(e) = file.symlink_metadata()
        && e.kind() == std::io::ErrorKind::NotFound
    {
        return Err(missing());
    }
    let unreadable = |_| "The card couldn't be read.".to_string();
    let mut f = archive::open_nofollow(file).map_err(unreadable)?;
    let len = f.metadata().map_err(unreadable)?.len();
    if !ps2card::is_size(len) {
        return Err("What is there now isn't a memory card Lodestar can read.".into());
    }
    let mut out = Vec::with_capacity(len as usize);
    std::io::Read::read_to_end(&mut f, &mut out).map_err(unreadable)?;
    // (Written to, or cut short, meanwhile.)
    if out.len() as u64 == len { Ok(out) } else { Err(CHANGED.into()) }
}

pub(super) const CHANGED: &str = "The card was written to just now. Close PCSX2 and try again.";

fn sha(bytes: &[u8]) -> String {
    use sha2::Digest;
    archive::hex(&sha2::Sha256::digest(bytes))
}

/// The card in the backup, whole and checked.
fn saved(ask: &Ask) -> Result<Vec<u8>, String> {
    let unreadable = |e: std::io::Error| restore::Error::Unreadable(e.to_string()).to_string();
    let mut zip = archive::Reader::open(&ask.backup).map_err(unreadable)?;
    let index = zip.index().map_err(unreadable)?;
    if index.format > archive::FORMAT {
        return Err(restore::Error::Newer.to_string());
    }
    let of = ask.card.split.game(&index.game, &index.store_name).key();
    if of != ask.card.game.key() && !ask.card.adopted.iter().any(|a| a.key() == of) {
        return Err(restore::Error::OtherGame(index.game.name.clone()).to_string());
    }
    let [file] = index.files.as_slice() else { return Err(not(put::No::Backup.line())) };
    if index.roots.len() != 1 || !ps2card::is_size(file.size) {
        return Err(not(put::No::Backup.line()));
    }
    let mut bytes = Vec::with_capacity(file.size as usize);
    zip.extract(file, &mut bytes).map_err(unreadable)?;
    Ok(bytes)
}

fn not(why: impl std::fmt::Display) -> String {
    format!("{why} Nothing was changed.")
}

fn put_back(ctx: &Ctx, ask: &Ask, running: &Mutex<HashSet<GameId>>) -> Result<restore::Restored, String> {
    let gone = || format!("{}.", crate::saves::away::line(&ctx.folder, &ctx.paths.home));
    let away = || if ctx.away().is_some() { Err(gone()) } else { Ok(()) };
    // The backup goes with its drive, whose folder may stay behind empty: a copy made in there since would
    // have the folder look as if it were the right one.
    let there = || if ask.backup.is_file() { away() } else { Err(gone()) };
    away().map_err(not)?;
    let (Some(emu), true) = (&ask.card.emu, !ask.folders.is_empty()) else { return Err(not(WHOLE)) };
    let file = card::file(&emu.game).ok_or_else(|| not(WHOLE))?.to_path_buf();
    let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else { return Err(not(WHOLE)) };
    // PCSX2, every install of it, or anything with the card open.
    let saves = emu.saves(&[]);
    let mut watch = Watch::of(std::slice::from_ref(&file), saves.programs.clone(), None, &ctx.paths.home);
    watch.named = Watch::named(&saves, &ctx.paths.home);
    busy_check(running, &watch).map_err(not)?;

    let saved = saved(ask)?;
    let before = read(&file).map_err(not)?;
    let was = sha(&before);
    if proof::is_there(&before, &saved, &ask.folders) == Ok(true) {
        return Ok(restore::Restored { same: true, ..Default::default() });
    }
    let new = put::put(before.clone(), saved.clone(), &ask.folders).map_err(|no| not(no.line()))?;
    #[cfg(test)]
    let new = if SPOILT.get() { [&new[..30], &[!new[30]], &new[31..]].concat() } else { new };
    if let Err(why) = proof::check(&before, &saved, &new, &ask.folders) {
        log::warn!("save backups: a new memory card didn't pass its check: {why}");
        return Err(not(format!("The new card Lodestar made didn't pass its check, so it wasn't used. {WHOLE}")));
    }

    // Written as a backup of the card, for the restore there is.
    let journal_dir = ctx.journal_dir();
    let need = 2 * new.len() as u64 + KEEP_FREE;
    if let Some(free) = restore::free_space(&journal_dir).filter(|free| *free < need) {
        return Err(restore::Error::Space(journal_dir, need, free).to_string());
    }
    let staged = |e: String| restore::Error::Stage(e).to_string();
    let made = Made::new(&journal_dir).map_err(|e| staged(e.to_string()))?;
    let backup = &made.dir.join(MADE_BACKUP);
    // (The card keeps its own. One that was read-only can be written to then, as after any restore.)
    let mode = std::fs::metadata(&file).map(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()));
    made.write(name, &new, mode.unwrap_or(0o600)).map_err(|e| staged(e.to_string()))?;
    let plan = archive::Plan {
        game: ask.card.game.clone(),
        kind: Kind::Manual,
        created: now(),
        roots: vec![archive::RootIn {
            path: made.card(),
            portable: find::portable(dir, None, None, &ctx.paths.home),
            files: vec![name.into()],
        }],
        skipped: vec![],
    };
    let about = archive::About {
        console: emu.console().to_string(),
        cores: vec![card::CORE.into()],
        store_name: ask.card.store_name(),
        ..Default::default()
    };
    let written = archive::write_about(backup, &plan, &about).map_err(|e| staged(e.to_string()))?;
    // The very card that was proven.
    if !matches!(written.files.as_slice(), [f] if f.sha256 == sha(&new)) {
        return Err(staged("it didn't read back correctly".into()));
    }

    let guard = guard::Guard::of(emu);
    let place = |i: &archive::Index| {
        let roots: Vec<archive::RootRec> = i
            .roots
            .iter()
            .map(|r| archive::RootRec { path: dir.to_string_lossy().into_owned(), ..r.clone() })
            .collect();
        if *i != written {
            return Err(restore::Error::Unreadable("it changed while it was read".into()));
        }
        guard.allows_restore(&roots, &i.files)?;
        Ok(restore::Placed { roots, left: vec![] })
    };
    // The game's folder among the backups, as it was at the first look: one made since is this restore's.
    let its = || store::game_dir(&ctx.folder, &ask.card.game);
    let which = || {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(its()).ok().map(|m| (m.dev(), m.ino()))
    };
    let first = std::cell::OnceCell::new();
    // Asked before the copy of the card here is made, and again right before it is replaced. Also right when the
    // new one is in place, it is a card nothing else wrote to.
    let ours = [was, sha(&new)];
    let idle = || {
        #[cfg(test)]
        at_look();
        there()?;
        busy_check(running, &watch)?;
        if !archive::sha_file(&file).is_some_and(|now| ours.contains(&now)) {
            return Err(CHANGED.to_string());
        }
        first.get_or_init(which);
        #[cfg(test)]
        at_look();
        Ok(())
    };
    let req = restore::Request {
        backup,
        game: ask.card.game.clone(),
        split: ask.card.split.clone(),
        store_name: ask.card.store_name(),
        also: vec![],
        place: &place,
        // (Only the card's own file, whatever else is in its folder.)
        fits: &|_| false,
        shared: &|_| true,
        fits_file: &|f| f == file,
        watch_dirs: saves.programs,
        steam_appid: None,
        windows: false,
        folder: &ctx.folder,
        there: true,
        journal_dir: &journal_dir,
        allowed: vec![],
        exact: vec![dir.to_path_buf()],
        never: ctx.never(),
        idle: &idle,
        now: now(),
        out: &[],
        rest: None,
        other_pc: None,
    };
    let r = restore::restore(&req, restore::Faults::default()).map_err(|e| {
        if first.get().is_some_and(|then| *then != which()) {
            // (Only when it is empty.)
            let _ = std::fs::remove_dir(its());
        }
        // (The copy of the card couldn't be made, as its folder is gone.)
        if matches!(e, restore::Error::Undo(_)) { there().err().map_or(e.to_string(), not) } else { e.to_string() }
    })?;
    #[cfg(test)]
    at_look();
    // (Whatever had it open wrote the old card back.)
    if archive::sha_file(&file).as_ref() == Some(&ours[0]) {
        return Err(CHANGED.into());
    }
    // (It came from Lodestar's own folder: nothing the player should hear of.)
    Ok(restore::Restored { moved: vec![], ..r })
}

#[cfg(test)]
mod tests;
