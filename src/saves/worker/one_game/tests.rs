//! One game put back on a made-up card, by whole jobs in a made-up home. No emulator is started.

use super::*;
use crate::emulation::detect::InstallKind;
use crate::saves::emu::EmuGame;
use crate::saves::emu::card::{CardFile, On};
use crate::saves::emu::guard::Roms;
use crate::saves::emu::ps2card::proof;
use crate::saves::emu::ps2card::tests::{File, card as made_card};
use crate::saves::emu::tests::{Home, home, write};
use std::fs;

pub(super) const QUEST: &str = "BASLUS-12345QUEST";
const RACER: &str = "BESLES-54321RACER";
const SYSTEM: &str = "BADATA-SYSTEM";

/// Quest and Racer on a card, each written on that day.
fn card_of(quest: u8, racer: u8) -> Vec<u8> {
    let (q, r) = ([("icon.sys", 964, quest), ("save", 70_000, quest)], [("save", 20_000, racer)]);
    let system: &[File] = &[("BXDATA-SYSTEM", 5, 1)];
    made_card(8, true, &[(SYSTEM, system), (QUEST, &q), (RACER, &r)])
}

pub(super) struct Setup {
    pub(super) h: Home,
    pub(super) file: PathBuf,
    pub(super) card: GameInfo,
    /// Of the first day.
    pub(super) backup: PathBuf,
    keep: crate::saves::rules::Keep,
}

impl Setup {
    pub(super) fn folder(&self) -> PathBuf {
        self.h.home.join("backups")
    }

    pub(super) fn ctx(&self) -> Ctx {
        Ctx {
            folder: self.folder(),
            chosen: true,
            limits: Arc::new(Mutex::new(store::Limits { keep: self.keep, ..Default::default() })),
            paths: crate::config::Paths {
                home: self.h.home.clone(),
                config_dir: self.h.home.join("lodestar/config"),
                data_dir: self.h.home.join("lodestar/data"),
                cache_dir: self.h.home.join("lodestar/cache"),
            },
            scan: Default::default(),
            online: false,
            cloud_backed: vec![],
            turn: None,
        }
    }

    pub(super) fn job(&self, job: Job, running: &[GameId]) -> Vec<Done> {
        let got = std::cell::RefCell::new(vec![]);
        let running = Mutex::new(running.iter().copied().collect());
        do_job(&self.ctx(), job, &mut None, &running, &|d| got.borrow_mut().push(d), &|| false);
        got.into_inner()
    }

    pub(super) fn ask(&self) -> Ask {
        Ask {
            card: self.card.clone(),
            backup: self.backup.clone(),
            name: "Quest".into(),
            folders: vec![QUEST.to_string()],
        }
    }

    pub(super) fn restore(&self, ask: Ask) -> Result<restore::Restored, String> {
        let got = self.job(Job::OneGame(Box::new(ask)), &[]);
        said(got)
    }

    pub(super) fn backups(&self) -> Vec<store::Backup> {
        store::list_game(&self.folder(), &self.card.game, &Default::default())
    }

    /// What is left of the new card's own files.
    pub(super) fn left(&self) -> usize {
        let all = fs::read_dir(self.ctx().journal_dir()).unwrap().flatten();
        all.filter(|e| e.file_name().to_string_lossy().starts_with(MADE)).count()
    }
}

fn said(got: Vec<Done>) -> Result<restore::Restored, String> {
    let of = |d| if let Done::Restored { result, name, .. } = d { Some((name, result)) } else { None };
    let (name, result) = got.into_iter().find_map(of).expect("an answer");
    assert!(name == "Quest" || result.is_err(), "it says which game went back: {name}");
    result
}

/// A card backed up on the first day, and as `now` since.
fn setup(now: &[u8]) -> Setup {
    let s = setup_with(|file| drop(write(file, &card_of(1, 1))));
    fs::write(&s.file, now).unwrap();
    s
}

/// The card that `make` puts at the place it is given, backed up.
pub(super) fn setup_with(make: impl Fn(&Path)) -> Setup {
    setup_of(&crate::saves::emu::pcsx2::CARDS, ".config/PCSX2/memcards/Mcd001.ps2", make)
}

/// … a card of `m` at `at` in the home folder, with the only install of its emulator.
pub(super) fn setup_of(m: &'static Maker, at: &str, make: impl Fn(&Path)) -> Setup {
    let mut h = home(m.platform, "games/Quest.iso", &[]);
    h.install(m.saver.id, m.name, InstallKind::Binary { path: h.home.join("bin").join(m.saver.program) });
    let file = h.home.join(at);
    make(&file);
    let c = CardFile { path: file.clone(), name: format!("{} memory card 1", m.name), on: On::Nothing };
    let game = card::item(&c, m, &h.home);
    let mut info = GameInfo::of(&game, &Default::default());
    info.emu = Some(EmuGame {
        game: Arc::new(game),
        reg: Some(Arc::new(h.reg.clone())),
        roms: Some(Arc::new(Roms::of([&h.game]))),
        alike: vec![],
    });
    let mut s = Setup { h, file, card: info, backup: PathBuf::new(), keep: Default::default() };
    fs::create_dir_all(s.folder()).unwrap();
    s.job(Job::Backup { games: vec![s.card.clone()], kind: Kind::Manual, by_hand: true }, &[]);
    // (Of another second than what is made next, which goes by its name.)
    let made = s.backups().remove(0).path;
    s.backup = made.with_file_name("2026-01-01_10-00-00.zip");
    fs::rename(made, &s.backup).unwrap();
    s
}

/// `f` with how often it was called, at each look (see `AT_LOOKS`).
pub(super) fn at_looks(mut f: impl FnMut(usize) + 'static) {
    let mut n = 0;
    let each = move || {
        n += 1;
        f(n);
    };
    AT_LOOKS.set(Some(Box::new(each)));
}

fn same_saves(a: &[u8], b: &[u8], folder: &str) -> bool {
    proof::is_there(a, b, &[folder.to_string()]).unwrap()
}

#[test]
fn one_game_goes_back_and_the_others_stay() {
    let now = card_of(5, 9);
    let s = setup(&now);
    let beside = write(&s.file.with_file_name("Mcd002.ps2"), &card_of(7, 7));
    let r = s.restore(s.ask()).unwrap();
    assert!(!r.same && r.moved.is_empty() && r.left.is_empty() && r.left_alone == 0, "{r:?}");
    assert!(s.ctx().by_hand().contains_key(&s.card.game.key()));
    let after = fs::read(&s.file).unwrap();
    assert!(same_saves(&after, &card_of(1, 1), QUEST) && !same_saves(&after, &now, QUEST));
    assert!(same_saves(&after, &now, RACER) && same_saves(&after, &now, SYSTEM));
    assert!(fs::read(beside).unwrap() == card_of(7, 7));
    // The card as it was is among its backups, and nothing else new. The limits know which one was restored.
    let all = s.backups();
    let undo = all.iter().find(|b| b.kind == Kind::BeforeRestore).unwrap().path.clone();
    assert_eq!((all.len(), r.undo.as_ref()), (2, Some(&undo)));
    let last = s.ctx().last_restored();
    assert!(last.len() == 1 && last.values().all(|p| s.folder().join(p) == s.backup), "{last:?}");
    assert_eq!(s.left(), 0);
    // Undone: the very same card.
    let undo = Job::Restore { game: s.card.clone(), backup: undo, agreed: vec![] };
    s.job(undo, &[]);
    assert!(fs::read(&s.file).unwrap() == now);
}

/// Looked at again once the new card is in place, that one is right too.
#[test]
fn the_new_card_counts_as_untouched() {
    let s = setup(&card_of(5, 9));
    let made = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let (data, file, to) = (s.ctx().journal_dir(), s.file.clone(), made.clone());
    // (As if it had been swapped in before the first look.)
    at_looks(move |n| {
        if n == 1 {
            let mut all = fs::read_dir(&data).unwrap().flatten().map(|e| e.path());
            let dir = all.find(|p| p.file_name().unwrap().to_str().unwrap().starts_with(MADE)).unwrap();
            *to.borrow_mut() = fs::read(dir.join("card/Mcd001.ps2")).unwrap();
            fs::write(&file, &*to.borrow()).unwrap();
        }
    });
    assert!(s.restore(s.ask()).unwrap().same);
    assert!(fs::read(&s.file).unwrap() == *made.borrow());
}

#[test]
fn a_game_that_is_the_same_already_changes_nothing() {
    let s = setup(&card_of(1, 9));
    let r = s.restore(s.ask()).unwrap();
    assert!(r.same && r.undo.is_none());
    assert!(fs::read(&s.file).unwrap() == card_of(1, 9) && s.backups().len() == 1);
}

/// The proof has the last word on the new card.
#[test]
fn a_new_card_that_came_out_wrong_is_never_used() {
    let s = setup(&card_of(5, 9));
    let looks = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = looks.clone();
    at_looks(move |n| count.set(n));
    SPOILT.set(true);
    let why = s.restore(s.ask()).unwrap_err();
    SPOILT.set(false);
    assert!(why.contains("didn't pass its check") && why.ends_with("Nothing was changed."), "{why}");
    assert!(fs::read(&s.file).unwrap() == card_of(5, 9) && s.backups().len() == 1);
    assert_eq!((looks.get(), s.left()), (0, 0), "it wasn't even written");
}

/// Neither the backup it came from nor the copy of the card goes by the limits, however few are kept.
#[test]
fn the_limits_leave_both_backups() {
    let mut s = setup(&card_of(5, 9));
    s.job(Job::Backup { games: vec![s.card.clone()], kind: Kind::Manual, by_hand: true }, &[]);
    s.keep = crate::saves::rules::Keep::Last(1);
    let undo = s.restore(s.ask()).unwrap().undo.unwrap();
    let left: Vec<PathBuf> = s.backups().into_iter().map(|b| b.path).collect();
    assert!(left.contains(&s.backup) && left.contains(&undo), "{left:?}");
}

/// PCSX2, or a game, starts once the new card is being made: before the copy of the card, and before the swap.
#[test]
fn not_when_a_game_starts_meanwhile() {
    for look in [1, 3] {
        let s = setup(&card_of(5, 9));
        let running = Arc::new(Mutex::new(HashSet::new()));
        let starts = running.clone();
        at_looks(move |n| {
            if n == look {
                starts.lock().insert(7);
            }
        });
        let got = std::cell::RefCell::new(vec![]);
        let job = Job::OneGame(Box::new(s.ask()));
        do_job(&s.ctx(), job, &mut None, &running, &|d| got.borrow_mut().push(d), &|| false);
        let why = said(got.into_inner()).unwrap_err();
        assert!(why.contains("Close the game"), "{look}: {why}");
        assert!(fs::read(&s.file).unwrap() == card_of(5, 9) && s.left() == 0, "{look}");
    }
}

/// Once the new card is in place, something writes the old one back: it isn't said to be restored.
#[test]
fn the_old_card_back_in_place_is_no_restore() {
    let s = setup(&card_of(5, 9));
    let file = s.file.clone();
    let wrote = std::rc::Rc::new(std::cell::Cell::new(false));
    let did = wrote.clone();
    at_looks(move |_| {
        if !did.get() && fs::read(&file).unwrap() != card_of(5, 9) {
            fs::write(&file, card_of(5, 9)).unwrap();
            did.set(true);
        }
    });
    let why = s.restore(s.ask()).unwrap_err();
    assert!(wrote.get(), "the new one was there");
    assert!(why.contains("written to just now"), "{why}");
    assert!(s.ctx().last_restored().is_empty() && s.left() == 0);
}

#[test]
fn not_while_a_game_runs() {
    let s = setup(&card_of(5, 9));
    // (Said at once, before anything is made.)
    at_looks(|_| panic!("too late"));
    let why = said(s.job(Job::OneGame(Box::new(s.ask())), &[7])).unwrap_err();
    assert!(why.contains("Close the game") && why.ends_with("Nothing was changed."), "{why}");
    assert!(fs::read(&s.file).unwrap() == card_of(5, 9) && s.backups().len() == 1);
}

/// The card is written to after the new one was made: before the copy of it is, and right before the swap.
#[test]
fn a_card_written_to_meanwhile_is_left_alone() {
    for look in [1, 3] {
        let s = setup(&card_of(5, 9));
        let file = s.file.clone();
        at_looks(move |n| {
            if n == look {
                fs::write(&file, card_of(6, 9)).unwrap();
            }
        });
        let why = s.restore(s.ask()).unwrap_err();
        assert!(why.contains("written to just now"), "{look}: {why}");
        assert!(fs::read(&s.file).unwrap() == card_of(6, 9), "{look}");
        assert_eq!(s.left(), 0);
    }
}

/// The backup folder goes away (its drive does): before the job, before each of the two looks, and right before
/// the copy of the card is made.
#[test]
fn a_backup_folder_that_goes_away_is_never_made_anew() {
    for look in [0, 1, 2, 3] {
        let s = setup(&card_of(5, 9));
        let (folder, gone) = (s.folder(), s.h.home.join("gone"));
        if look == 0 {
            fs::rename(&folder, &gone).unwrap();
        }
        let (from, to) = (folder.clone(), gone.clone());
        at_looks(move |n| {
            if n == look {
                fs::rename(&from, &to).unwrap();
            }
        });
        let why = s.restore(s.ask()).unwrap_err();
        assert!(why.contains("The backup folder isn't there"), "{look}: {why}");
        assert!(!folder.exists(), "{look}");
        assert!(fs::read(&s.file).unwrap() == card_of(5, 9), "{look}");
        assert_eq!(s.left(), 0);
    }
}

/// The same with a drive whose folder stays behind, empty, on another one.
#[test]
fn an_empty_folder_left_by_a_drive_is_not_the_backup_folder() {
    for look in [0, 1, 2, 3] {
        let s = setup(&card_of(5, 9));
        let (folder, gone) = (s.folder(), s.h.home.join("gone"));
        let (from, to) = (folder.clone(), gone.clone());
        let go = move || {
            fs::rename(&from, &to).unwrap();
            fs::create_dir(&from).unwrap();
        };
        if look == 0 {
            go();
        }
        at_looks(move |n| {
            if n == look {
                go();
            }
        });
        let why = s.restore(s.ask()).unwrap_err();
        assert!(why.contains("The backup folder isn't there"), "{look}: {why}");
        assert!(fs::read(&s.file).unwrap() == card_of(5, 9), "{look}");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "{look}: nothing is left in it");
        assert!(gone.join(s.backup.strip_prefix(&folder).unwrap()).is_file(), "{look}");
        assert_eq!(s.left(), 0);
    }
}

/// A folder that was there before, empty or not, isn't this restore's to remove.
#[test]
fn a_game_folder_that_was_there_stays() {
    let s = setup(&card_of(5, 9));
    let its = store::game_dir(&s.folder(), &s.card.game);
    let (dir, file) = (its.clone(), s.file.clone());
    at_looks(move |n| {
        if n == 3 {
            fs::write(&file, card_of(6, 9)).unwrap();
        }
    });
    s.restore(s.ask()).unwrap_err();
    assert!(dir.is_dir() && s.backups().len() == 1);
}

#[test]
fn the_new_card_is_for_the_players_eyes_only() {
    use std::os::unix::fs::PermissionsExt;
    let s = setup(&card_of(5, 9));
    fs::set_permissions(&s.file, fs::Permissions::from_mode(0o664)).unwrap();
    let data = s.ctx().journal_dir();
    let seen = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = seen.clone();
    at_looks(move |_| {
        let mut all = fs::read_dir(&data).unwrap().flatten().map(|e| e.path());
        let dir = all.find(|p| p.file_name().unwrap().to_str().unwrap().starts_with(MADE)).unwrap();
        assert!(dir.join("card/Mcd001.ps2").exists());
        for f in [dir.clone(), dir.join("card")] {
            assert_eq!(fs::metadata(f).unwrap().permissions().mode() & 0o777, 0o700);
        }
        count.set(count.get() + 1);
    });
    s.restore(s.ask()).unwrap();
    assert!(seen.get() >= 4 && s.left() == 0);
    assert_eq!(fs::metadata(&s.file).unwrap().permissions().mode() & 0o777, 0o664, "the card keeps its own");
}

/// What a cut-off one left goes with the next job, whatever that is, but not while a restore waits.
#[test]
fn what_a_cut_off_one_left_is_removed() {
    let s = setup(&card_of(5, 9));
    let data = s.ctx().journal_dir();
    let left = data.join("one-game-1-1");
    let fill = || {
        write(&left.join("card/Mcd001.ps2"), b"card");
        write(&left.join(MADE_BACKUP), b"zip");
    };
    fill();
    let waiting = write(&data.join("restore-journal.waiting-1.json"), b"not one of ours");
    clean(&data);
    assert!(left.join(MADE_BACKUP).exists() && left.join("card/Mcd001.ps2").exists());
    fs::remove_file(waiting).unwrap();
    s.job(Job::Look { game: s.card.clone() }, &[]);
    assert!(!left.exists());
    // Something else in there is nothing of ours.
    fill();
    write(&left.join("mine.txt"), b"x");
    clean(&data);
    assert!(left.join("mine.txt").exists() && !left.join(MADE_BACKUP).exists());
}

#[test]
fn a_failure_half_way_leaves_nothing_behind() {
    for look in [1, 3] {
        let s = setup(&card_of(5, 9));
        at_looks(move |n| assert!(n != look, "stopped here"));
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.restore(s.ask())));
        AT_LOOKS.set(None);
        assert!(stopped.is_err());
        // (With the restore begun, it is cleaned up first, by the next job.)
        assert_eq!(s.left(), if look == 1 { 0 } else { 1 });
        s.job(Job::Look { game: s.card.clone() }, &[]);
        assert_eq!(s.left(), 0, "{look}");
        assert!(fs::read(&s.file).unwrap() == card_of(5, 9), "{look}");
    }
}

#[test]
fn refused_with_the_reason() {
    let s = setup(&card_of(5, 9));
    let refused = |ask: Ask, says: &str| {
        let before = fs::read(&s.file).ok();
        let why = s.restore(ask).unwrap_err();
        assert!(why.contains(says), "{why}");
        assert!(fs::read(&s.file).ok() == before && s.backups().len() == 1 && s.left() == 0);
    };
    // Another game's backup under the same roof.
    let mut other = s.ask();
    other.card.game.source_id = "card:<home>/Other/Mcd001.ps2".into();
    refused(other, "");
    // A game that isn't in the backup.
    refused(Ask { folders: vec!["BASLUS-00000NONE".into()], ..s.ask() }, "Nothing was changed");
    // What is on the card can't be read, it isn't a card, it isn't there.
    let mut damaged = card_of(5, 9);
    damaged[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(&s.file, damaged).unwrap();
    refused(s.ask(), "Nothing was changed");
    fs::write(&s.file, b"notes").unwrap();
    refused(s.ask(), "isn't a memory card");
    fs::remove_file(&s.file).unwrap();
    refused(s.ask(), "isn't on this computer now");
    // It is a link to one now: there, but not to be followed.
    let real = write(&s.h.home.join("elsewhere.ps2"), &card_of(5, 9));
    std::os::unix::fs::symlink(real, &s.file).unwrap();
    refused(s.ask(), "couldn't be read");
    fs::remove_file(&s.file).unwrap();
    // The backup is damaged.
    fs::write(&s.file, card_of(5, 9)).unwrap();
    let mut zip = fs::read(&s.backup).unwrap();
    let at = zip.len() / 3;
    zip[at] ^= 0xff;
    fs::write(&s.backup, zip).unwrap();
    refused(s.ask(), "");
}
