//! One game's saves out of a memory card's backup, every other game on the card left as it is ([`Job::OneGame`]).
//!
//! A new card is made in memory of the one here and the backup's ([`Alone::put`]), and proven to be right by code
//! that shares nothing with that ([`Alone::check`]). Only then it is written, into a backup of its own in
//! Lodestar's data folder, and that is restored as any other (`restore`): the card here is backed up first, and
//! replaced whole or not at all. Before both, the card has to be the very one the new card was made of.
//!
//! A card that PCSX2 keeps as a folder goes the same way ([`folder`]): the new one is the card here with the
//! game's folders from the backup. It is put together whole, though most of its files won't be touched, so that
//! the copy made first is of the whole card: one with a single game in it would take the others away when it is
//! restored.

use super::*;
use crate::saves::emu::card::Maker;
use crate::saves::emu::card::alone::{Alone, No};
use crate::saves::emu::{EmuGame, card, foldercard, guard};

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
    /// The new card's files by their place beside other cards, with their checksums.
    sums: foldercard::Sums,
}

fn waits(journal_dir: &Path) -> bool {
    restore::unfinished(journal_dir, &HashSet::new())
}

impl Made {
    fn new(journal_dir: &Path) -> std::io::Result<Made> {
        let dir = journal_dir.join(format!("{MADE}{}-{}", std::process::id(), now()));
        let made =
            Made { dir, waits: waits(journal_dir), journal_dir: journal_dir.to_path_buf(), sums: Default::default() };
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
    fn write(&self, name: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let at = self.card().join(name);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(at)?;
        f.write_all(bytes)?;
        f.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))
    }

    /// The new card as the backup `to` of the card `ask` is about, which is in `dir`.
    fn back_up(
        &self,
        ask: &Ask,
        (emu, m): (&EmuGame, &Maker),
        dir: &Path,
        home: &Path,
        to: &Path,
    ) -> Result<archive::Index, String> {
        let plan = archive::Plan {
            game: ask.card.game.clone(),
            kind: Kind::Manual,
            created: now(),
            roots: vec![archive::RootIn {
                path: self.card(),
                portable: find::portable(dir, None, None, home),
                files: self.sums.keys().cloned().collect(),
            }],
            skipped: vec![],
        };
        let about = archive::About {
            console: emu.console().to_string(),
            cores: vec![m.saver.name.into()],
            store_name: ask.card.store_name(),
            ..Default::default()
        };
        let written = archive::write_about(to, &plan, &about).map_err(|e| e.to_string())?;
        let is = |f: &archive::FileRec| self.sums.get(Path::new(&f.rel)) == Some(&f.sha256);
        let whole = written.files.len() == self.sums.len() && written.files.iter().all(is);
        whole.then_some(written).ok_or_else(|| "it didn't read back correctly".into())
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

/// Only what is made here, by name: a card and a backup. (A card may be a folder. Links aren't followed.)
fn remove(dir: &Path) {
    let card = dir.join("card");
    let zip = dir.join(MADE_BACKUP);
    for f in [archive::part_path(&zip), zip] {
        let _ = std::fs::remove_file(f);
    }
    let _ = std::fs::remove_dir_all(card);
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

/// The bytes of the card of `m` at `file`.
fn read(file: &Path, m: &Maker) -> Result<Vec<u8>, String> {
    let missing = || "The card isn't on this computer now, so there is nothing to put one game on.".to_string();
    if let Err(e) = file.symlink_metadata()
        && e.kind() == std::io::ErrorKind::NotFound
    {
        return Err(missing());
    }
    let unreadable = |_| "The card couldn't be read.".to_string();
    let mut f = archive::open_nofollow(file).map_err(unreadable)?;
    let len = f.metadata().map_err(unreadable)?.len();
    if !(m.format.is_size)(len) {
        return Err("What is there now isn't a memory card Lodestar can read.".into());
    }
    let mut out = Vec::with_capacity(len as usize);
    std::io::Read::read_to_end(&mut f, &mut out).map_err(unreadable)?;
    // (Written to, or cut short, meanwhile.)
    if out.len() as u64 == len { Ok(out) } else { Err(changed(m)) }
}

pub(super) fn changed(m: &Maker) -> String {
    format!("The card was written to just now. Close {} and try again.", m.name)
}

fn sha(bytes: &[u8]) -> String {
    use sha2::Digest;
    archive::hex(&sha2::Sha256::digest(bytes))
}

/// The backup, which has to be one of the card's.
fn opened(ask: &Ask) -> Result<(archive::Reader, archive::Index), String> {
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
    Ok((zip, index))
}

/// The card in the backup, whole and checked.
fn saved(ask: &Ask, m: &Maker) -> Result<Vec<u8>, String> {
    let (mut zip, index) = opened(ask)?;
    let [file] = index.files.as_slice() else { return Err(not(No::Backup.line(m))) };
    if index.roots.len() != 1 || !(m.format.is_size)(file.size) {
        return Err(not(No::Backup.line(m)));
    }
    let mut bytes = Vec::with_capacity(file.size as usize);
    zip.extract(file, &mut bytes).map_err(|e| restore::Error::Unreadable(e.to_string()).to_string())?;
    Ok(bytes)
}

fn not(why: impl std::fmt::Display) -> String {
    format!("{why} Nothing was changed.")
}

/// A new card, ready to go in place of the one here.
struct New {
    made: Made,
    /// What is there now is the card the new one was made of, or on its way to be the new one.
    is_ours: Box<dyn Fn() -> bool>,
    /// The old card is there.
    was_put_back: Box<dyn Fn() -> bool>,
    /// For a card that is a folder: what else goes from it.
    rest: Option<restore::Rest>,
}

/// There is room for a new card of `len` bytes, and for its backup.
fn room(journal_dir: &Path, len: u64) -> Result<(), String> {
    let need = 2 * len + KEEP_FREE;
    match restore::free_space(journal_dir).filter(|free| *free < need) {
        Some(free) => Err(restore::Error::Space(journal_dir.to_path_buf(), need, free).to_string()),
        None => Ok(()),
    }
}

/// The new card for the file `file`. None: the game is on it as in the backup already.
fn put(ask: &Ask, (m, alone): (&Maker, &Alone), file: &Path, journal_dir: &Path) -> Result<Option<New>, String> {
    let saved = saved(ask, m)?;
    let before = read(file, m).map_err(not)?;
    if (alone.is_there)(&before, &saved, &ask.folders) == Ok(true) {
        return Ok(None);
    }
    let new = (alone.put)(before.clone(), saved.clone(), &ask.folders).map_err(|no| not(no.line(m)))?;
    #[cfg(test)]
    let new = if SPOILT.get() { [&new[..30], &[!new[30]], &new[31..]].concat() } else { new };
    if let Err(why) = (alone.check)(&before, &saved, &new, &ask.folders) {
        return Err(unproven(why));
    }
    room(journal_dir, new.len() as u64)?;
    let staged = |e: std::io::Error| restore::Error::Stage(e.to_string()).to_string();
    let mut made = Made::new(journal_dir).map_err(staged)?;
    // (The card keeps its own. One that was read-only can be written to then, as after any restore.)
    let mode = std::fs::metadata(file).map(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()));
    let name = PathBuf::from(file.file_name().unwrap_or_default());
    made.write(&name, &new, mode.unwrap_or(0o600)).map_err(staged)?;
    let ours = [sha(&before), sha(&new)];
    // The very card that was proven.
    made.sums = [(name, ours[1].clone())].into();
    let (at, old) = (file.to_path_buf(), ours[0].clone());
    Ok(Some(New {
        made,
        was_put_back: Box::new(move || archive::sha_file(&at).as_ref() == Some(&old)),
        is_ours: Box::new({
            let at = file.to_path_buf();
            move || archive::sha_file(&at).is_some_and(|now| ours.contains(&now))
        }),
        rest: None,
    }))
}

fn unproven(why: impl std::fmt::Display) -> String {
    log::warn!("save backups: a new memory card didn't pass its check: {why}");
    not(format!("The new card Lodestar made didn't pass its check, so it wasn't used. {WHOLE}"))
}

fn put_back(ctx: &Ctx, ask: &Ask, running: &Mutex<HashSet<GameId>>) -> Result<restore::Restored, String> {
    let gone = || format!("{}.", crate::saves::away::line(&ctx.folder, &ctx.paths.home));
    let away = || if ctx.away().is_some() { Err(gone()) } else { Ok(()) };
    // The backup goes with its drive, whose folder may stay behind empty: a copy made in there since would
    // have the folder look as if it were the right one.
    let there = || if ask.backup.is_file() { away() } else { Err(gone()) };
    away().map_err(not)?;
    let (Some(emu), true) = (&ask.card.emu, !ask.folders.is_empty()) else { return Err(not(WHOLE)) };
    let one = card::maker_of(&emu.game).and_then(|m| Some((m, m.one_game.as_ref()?)));
    let ((m, alone), file) = one.zip(card::file(&emu.game)).ok_or_else(|| not(WHOLE))?;
    let file = file.to_path_buf();
    let dir = file.parent().ok_or_else(|| not(WHOLE))?;
    // The emulator, every install of it, or anything with the card open.
    let saves = emu.saves(&[]);
    let mut watch = Watch::of(std::slice::from_ref(&file), saves.programs.clone(), None, &ctx.paths.home);
    watch.named = Watch::named(&saves, &ctx.paths.home);
    busy_check(running, &watch).map_err(not)?;

    let journal_dir = ctx.journal_dir();
    let new = if file.is_dir() && alone.folders {
        folder::put(ask, m, &file, &journal_dir)?
    } else {
        put(ask, (m, alone), &file, &journal_dir)?
    };
    let Some(New { made, is_ours, was_put_back, rest }) = new else {
        return Ok(restore::Restored { same: true, ..Default::default() });
    };
    // Written as a backup of the card, for the restore there is.
    let staged = |e: String| restore::Error::Stage(e).to_string();
    let backup = &made.dir.join(MADE_BACKUP);
    let written = made.back_up(ask, (emu, m), dir, &ctx.paths.home, backup).map_err(staged)?;

    let guard = guard::Guard::of(emu, &saves);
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
    let idle = || {
        #[cfg(test)]
        at_look();
        there()?;
        busy_check(running, &watch)?;
        if !is_ours() {
            return Err(changed(m));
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
        // (Only the card's own files, whatever else is in its folder.)
        fits: &|_| false,
        shared: &|_| true,
        fits_file: &|f| saves.holds(f),
        watch_dirs: saves.programs.clone(),
        watch_names: watch.names(),
        steam_appid: None,
        windows: false,
        folder: &ctx.folder,
        there: true,
        journal_dir: &journal_dir,
        allowed: vec![],
        exact: vec![dir.to_path_buf()],
        never: ctx.never(),
        idle: &idle,
        turn: ctx.turn.as_deref(),
        now: now(),
        out: &[],
        rest: rest.as_ref(),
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
    if was_put_back() {
        return Err(changed(m));
    }
    // (It came from Lodestar's own folder: nothing the player should hear of.)
    Ok(restore::Restored { moved: vec![], ..r })
}

mod folder;

#[cfg(test)]
mod other_cards_tests;
#[cfg(test)]
mod tests;
