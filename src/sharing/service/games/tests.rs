//! Games over a connection of this computer with itself, whole and cut off.

use super::super::super::copy::give::tests::{game, roms};
use super::super::super::copy::journal::{About, Journal};
use super::super::super::copy::run::{Control, End, There, run};
use super::super::super::copy::take::{Copy, Stop};
use super::super::tests::{at, connected, home, id, start, until};
use super::super::{PublicKey, Service, links};
use super::*;
use crate::sharing::games::{Rom, Told};
use crate::sharing::service::Question;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::time::Duration;

const QUEST: GameId = 7;

struct Two {
    /// The desktop's games, and where the laptop's go.
    roms: tempfile::TempDir,
    here: tempfile::TempDir,
    desk: Arc<Service>,
    lap: Service,
    /// The laptop's key, and the desktop's.
    keys: (PublicKey, PublicKey),
    /// How often the desktop's app was asked.
    asked: Arc<AtomicUsize>,
    over: Arc<AtomicBool>,
}

impl Two {
    fn new(files: &'static [&'static str]) -> Two {
        let (a, b) = (id(), id());
        let desk = Arc::new(start(&a, "Desktop", vec![(b.public(), None)], vec![home()]));
        let lap = start(&b, "Laptop", vec![(a.public(), Some(at(&desk)))], vec![home()]);
        let t = Two {
            roms: roms(files),
            here: tempfile::tempdir().unwrap(),
            desk,
            lap,
            keys: (b.public(), a.public()),
            asked: Arc::default(),
            over: Arc::default(),
        };
        t.connected();
        t.gives(true);
        // The desktop's app.
        let (desk, asked, over, dir) = (t.desk.clone(), t.asked.clone(), t.over.clone(), t.roms.path().to_path_buf());
        std::thread::spawn(move || {
            while !over.load(Ordering::Relaxed) {
                match desk.next_question() {
                    Some(Question { what: Asked::Files { game: QUEST, reply }, .. }) => {
                        asked.fetch_add(1, Ordering::Relaxed);
                        let given = Given::rom(&game(&dir, files[0], files), &dir, &[]);
                        let _ = reply.send(given.map(Arc::new).map_err(|_| No::NotThere));
                    }
                    Some(Question { what: Asked::Games { reply }, .. }) => drop(reply.send(vec![])),
                    Some(Question { what: Asked::Installed { reply }, .. }) => {
                        asked.fetch_add(1, Ordering::Relaxed);
                        drop(reply.send(Ok(Installed { games: (0..MANY).map(shown).collect(), looking: true })));
                    }
                    Some(Question { what: Asked::Files { reply, .. }, .. }) => drop(reply.send(Err(No::NotThere))),
                    _ => std::thread::sleep(Duration::from_millis(2)),
                }
            }
        });
        t
    }

    fn connected(&self) {
        let asking = || self.lap.inner.links.lock().has(&self.keys.1, links::Kind::Asking);
        assert!(until(|| connected(&self.lap, self.keys.1) && asking()));
    }

    fn gives(&self, on: bool) {
        self.desk.set_gives(on.then_some(self.keys.0).into_iter().collect::<BTreeSet<_>>());
    }

    fn there(&self) -> There {
        There { asker: self.lap.asker(self.keys.1), game: QUEST, control: Control::default() }
    }

    fn files(&self, game: GameId) -> Result<Listed, Not> {
        self.lap.asker(self.keys.1).game_files(game).recv().unwrap_or(Err(Not::Connected))
    }

    fn shown(&self) -> Result<Vec<Shown>, Not> {
        self.lap.asker(self.keys.1).installed().recv().unwrap_or(Err(Not::Connected))
    }

    fn piece(&self, l: &str, file: usize, from: u64, size: usize) -> Result<Option<Vec<u8>>, Not> {
        let mut said = self.pieces(l, &[(file, from, size)])?;
        said.pop().unwrap()
    }

    fn pieces(&self, l: &str, wants: &[(usize, u64, usize)]) -> Result<Vec<Piece>, Not> {
        let asker = self.lap.asker(self.keys.1);
        asker.pieces(l.into(), wants.iter().copied().map(want).collect()).recv().unwrap_or(Err(Not::Connected))
    }

    fn data(&self) -> PathBuf {
        self.here.path().join("data")
    }

    fn copy(&self) -> Copy {
        let l = self.files(QUEST).unwrap();
        let into = self.here.path().join("roms");
        let about = About {
            pc: 1,
            game: QUEST,
            name: "Quest".into(),
            into,
            main: l.main,
            rom: true,
            proton: None,
            saves: false,
            prefix: None,
        };
        Copy::start(&self.data(), about, l.entries).unwrap()
    }

    fn is_here(&self, files: &[&str]) {
        for f in files {
            assert_eq!(std::fs::read_to_string(self.here.path().join("roms").join(f)).unwrap(), *f);
        }
        assert!(Journal::all(&self.data()).is_empty());
    }
}

fn want((file, from, size): (usize, u64, usize)) -> Want {
    Want { file, from, size }
}

impl Drop for Two {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

/// More than go in one message.
const MANY: GameId = 3_000;

fn shown(id: GameId) -> Shown {
    let name = format!("{id:0200}");
    let told = Told { id, name, source: "steam".into(), store_id: None, installed: true, version: None, rom: None };
    Shown { told, size: Some(id as u64), pc: None, ready: false }
}

#[test]
fn the_games_that_are_installed_there_are_told() {
    let t = Two::new(FILES);
    assert_eq!(t.shown().unwrap(), (0..MANY).map(shown).collect::<Vec<_>>());
    assert_eq!(t.asked.load(Ordering::Relaxed), 1);
}

/// The same list isn't sent again; that more comes soon is told all the same.
#[test]
fn a_list_that_is_known_isnt_told_again() {
    let t = Two::new(FILES);
    let ask = |known: Option<&str>| {
        let asker = t.lap.asker(t.keys.1);
        asker.installed_since(known.map(Into::into)).recv().unwrap().unwrap()
    };
    let first = ask(None);
    assert_eq!((first.games.as_ref().unwrap().len(), first.looking), (MANY as usize, true));
    let again = ask(first.tag.as_deref());
    assert_eq!(again, List { games: None, ..first.clone() });
    assert_eq!(ask(Some("another")), first);
}

const FILES: &[&str] = &["quest.cue", "tracks/one, a little longer than a block.bin", "tracks/two.bin"];

#[test]
fn a_game_is_copied_over_a_connection() {
    let t = Two::new(FILES);
    let (mut c, there) = (t.copy(), t.there());
    assert_eq!(run(&mut c, &there, &there.control), Ok(t.here.path().join("roms/quest.cue")));
    t.is_here(FILES);
    assert_eq!(there.control.now().0, FILES.iter().map(|f| f.len() as u64).sum::<u64>());
}

/// Nothing is told or read for a PC that may not have games, and the app isn't even asked.
#[test]
fn a_pc_that_may_not_have_games_gets_none() {
    let t = Two::new(FILES);
    t.gives(false);
    let no = Err(Not::No(No::Off));
    assert_eq!(t.files(QUEST), no);
    assert_eq!(t.shown(), Err(Not::No(No::Off)));
    assert_eq!(t.piece("", 0, 0, 1), Err(Not::No(No::Off)));
    assert_eq!(t.asked.load(Ordering::Relaxed), 0);
    // Switched off half way: the next piece isn't sent, nor when it is on again without the files being told anew.
    t.gives(true);
    let l = t.files(QUEST).unwrap();
    assert_eq!(l.entries.len(), 3);
    let l = l.list.as_str();
    assert_eq!(t.piece(l, 0, 0, 5), Ok(Some(b"quest".to_vec())));
    t.gives(false);
    assert_eq!(t.piece(l, 0, 0, 5), Err(Not::No(No::Off)));
    assert_eq!(t.files(QUEST), no);
    t.gives(true);
    assert_eq!(t.piece(l, 0, 0, 5), Err(Not::No(No::NotThere)));
    t.desk.remove(t.keys.0);
    assert!(t.desk.inner.gives.lock().is_empty(), "a removed PC may have none either");
}

/// Names go on the page as one short line, whatever that PC calls its games.
#[test]
fn what_a_pc_tells_of_is_fit_to_be_shown() {
    let mut s = shown(1);
    s.told.name = format!("Quest\n\u{202e}is here{}", "!".repeat(5000));
    s.told.version = Some("version".repeat(5000));
    s.told.rom = Some(Rom { console: "x\0y".into(), crc: None, serial: None, region: None });
    let s = to_show(s);
    assert!(s.told.name.starts_with("Quest is here!!") && s.told.name.chars().count() == LONGEST, "{}", s.told.name);
    assert_eq!(s.told.version.as_deref().map(str::len), Some(LONGEST));
    assert_eq!(s.told.rom.unwrap().console, "xy");
    assert_eq!(fit_to_show("\u{200b}\n"), "(no name)");
}

/// Each of them is compared with all others of its name, so a list can't be made of one name.
#[test]
fn no_list_is_full_of_one_name() {
    let mut all: Vec<Shown> = (0..500).map(shown).collect();
    all.iter_mut().skip(1).for_each(|s| s.told.name = "Same".into());
    all[0].told.name = "Another".into();
    not_too_many_alike(&mut all);
    assert_eq!(all.len(), 1 + MOST_OF_ONE_NAME);
}

#[test]
fn only_what_was_told_of_can_be_asked_for() {
    let t = Two::new(FILES);
    assert_eq!(t.files(8), Err(Not::No(No::NotThere)));
    let l = t.files(QUEST).unwrap().list;
    assert_eq!(t.piece("another", 0, 0, 1), Err(Not::No(No::NotThere)));
    for (file, from, size) in [(3, 0, 1), (0, 9, 1), (0, 0, 10), (0, u64::MAX, 2), (0, 0, 0), (0, 0, MOST_PIECE + 1)] {
        assert_eq!(t.piece(&l, file, from, size), Err(Not::No(No::Failed)), "{file} {from} {size}");
    }
    assert_eq!(t.piece(&l, 0, 6, 3), Ok(Some(b"cue".to_vec())), "and the connection goes on");
}

#[test]
fn a_game_that_is_played_there_holds_the_copy_up() {
    let t = Two::new(FILES);
    let (mut c, there) = (t.copy(), t.there());
    t.desk.set_playing(true);
    assert_eq!(run(&mut c, &there, &there.control), Err(End::There(Not::No(No::Running))));
    assert_eq!(t.asked.load(Ordering::Relaxed), 1, "it didn't even look for the files (once before, for `copy`)");
    assert!(t.files(QUEST).is_ok(), "the player may look");
    t.desk.set_playing(false);
    assert!(run(&mut c, &there, &there.control).is_ok());
    t.is_here(FILES);
}

/// The connection ends in the middle, and the copy goes on over the next one, which was told of no files yet.
#[test]
fn a_copy_goes_on_over_a_new_connection() {
    let t = Two::new(FILES);
    let there = t.there();
    let mut c = t.copy();
    let l = t.files(QUEST).unwrap().list;
    let w = c.next().unwrap();
    let bytes = t.piece(&l, w.file, w.from, w.size).unwrap().unwrap();
    c.put(w, &bytes).unwrap();
    let id = c.id().to_string();
    drop(c);
    t.lap.inner.links.lock().end_all();
    assert!(until(|| !connected(&t.lap, t.keys.1) || t.piece(&l, 0, 0, 1) == Err(Not::No(No::NotThere))));
    t.connected();
    let mut c = Copy::go_on(&t.data(), &id, &mut |_| true).unwrap();
    assert_eq!(c.progress().0, w.size as u64);
    let done = until(|| match run(&mut c, &there, &there.control) {
        Err(End::There(Not::Connected)) => false,
        other => {
            other.unwrap();
            true
        }
    });
    assert!(done);
    t.is_here(FILES);
}

#[test]
fn a_file_that_changed_there_is_told_of() {
    let t = Two::new(FILES);
    let mut c = t.copy();
    let two = t.roms.path().join("tracks/two.bin");
    std::fs::write(&two, "another").unwrap();
    let l = t.files(QUEST).unwrap().list;
    std::fs::write(&two, "another one").unwrap();
    assert_eq!(t.piece(&l, 2, 0, 3), Ok(None));
    let there = t.there();
    run(&mut c, &there, &there.control).unwrap();
    assert_eq!(std::fs::read_to_string(t.here.path().join("roms/tracks/two.bin")).unwrap(), "another one");
}

/// Something else is asked for in between: it doesn't wait until the game is there.
#[test]
fn other_questions_go_in_between() {
    let t = Two::new(FILES);
    let first = t.files(QUEST).unwrap().list;
    let l = || first.clone();
    let asker = t.lap.asker(t.keys.1);
    let one = |at| asker.pieces(l(), vec![want(at)]);
    let (a, games, b) = (one((0, 0, 5)), asker.games(), one((0, 6, 3)));
    assert_eq!(a.recv().unwrap(), Ok(vec![Ok(Some(b"quest".to_vec()))]));
    assert_eq!(games.recv().unwrap(), Ok(vec![]));
    assert_eq!(b.recv().unwrap(), Ok(vec![Ok(Some(b"cue".to_vec()))]));
    // Another game's files, or this one's as they are by now: the first list still means what it said.
    std::fs::write(t.roms.path().join(FILES[2]), "more of it now, and at another time").unwrap();
    let second = t.files(QUEST).unwrap();
    assert_ne!(second.list, first);
    assert_eq!(t.piece(&first, 2, 0, 3), Ok(None));
    assert_eq!(t.piece(&second.list, 2, 0, 4), Ok(Some(b"more".to_vec())));
    assert_eq!(t.piece(&first, 0, 0, 5), Ok(Some(b"quest".to_vec())));
    // However many others come, the one that is read in between stays.
    for _ in 0..2 * LISTS {
        t.files(QUEST).unwrap();
        assert_eq!(t.piece(&first, 0, 0, 5), Ok(Some(b"quest".to_vec())));
    }
    // Not for ever: too many came since.
    for _ in 0..LISTS {
        t.files(QUEST).unwrap();
    }
    assert_eq!(t.piece(&first, 0, 0, 5), Err(Not::No(No::NotThere)));
}

/// Switched off while the app was still looking for the files.
#[test]
fn permission_is_looked_at_again_before_the_files_are_told() {
    let t = Two::new(FILES);
    t.over.store(true, Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(50));
    let said = t.lap.asker(t.keys.1).game_files(QUEST);
    let mut asked = None;
    assert!(until(|| {
        asked = t.desk.next_question();
        asked.is_some()
    }));
    let Some(Question { what: Asked::Files { reply, .. }, .. }) = asked else { panic!("another question") };
    t.gives(false);
    let dir = t.roms.path();
    reply.send(Ok(Arc::new(Given::rom(&game(dir, FILES[0], FILES), dir, &[]).unwrap()))).unwrap();
    assert_eq!(said.recv().unwrap(), Err(Not::No(No::Off)));
}

/// All of them are answered, whatever becomes of one: the next question gets its own answer.
#[test]
fn several_pieces_come_in_one_go() {
    let t = Two::new(FILES);
    let l = t.files(QUEST).unwrap().list;
    let quest = || Ok(Some(b"quest".to_vec()));
    assert_eq!(t.pieces(&l, &[(0, 0, 5); 64]), Ok(vec![quest(); 64]));
    std::fs::write(t.roms.path().join(FILES[1]), "another").unwrap();
    assert_eq!(t.pieces(&l, &[(0, 0, 5), (1, 0, 3), (0, 0, 5)]), Ok(vec![quest(), Ok(None)]));
    assert_eq!(t.pieces(&l, &[(0, 0, 5), (9, 0, 3), (1, 0, 3)]), Ok(vec![quest(), Err(Not::No(No::Failed))]));
    assert_eq!(t.piece(&l, 0, 6, 3), Ok(Some(b"cue".to_vec())));
}

/// More than goes through the connection at once.
#[test]
fn a_large_piece_comes_whole() {
    let t = Two::new(FILES);
    let bytes: Vec<u8> = (0..300_001u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(t.roms.path().join(FILES[2]), &bytes).unwrap();
    let l = t.files(QUEST).unwrap().list;
    assert_eq!(t.piece(&l, 2, 1, 300_000).unwrap().unwrap(), &bytes[1..]);
    assert_eq!(t.piece(&l, 0, 0, 5), Ok(Some(b"quest".to_vec())));
    // As many at once, and as much, as a copy asks for: neither PC waits for the other to read.
    let wants: Vec<_> = (0..64).map(|n| (2, n, 128 << 10)).collect();
    let all = t.pieces(&l, &wants).unwrap();
    assert!(all.len() == 64);
    for (n, piece) in all.into_iter().enumerate() {
        assert!(piece.unwrap().unwrap() == bytes[n..][..128 << 10], "{n}");
    }
}

#[test]
fn a_long_list_comes_in_pieces() {
    let e = |n: usize| Entry { path: format!("{n:0200}"), what: crate::sharing::copy::list::What::Folder };
    let given = Given { entries: (0..5000).map(e).collect(), left: vec!["x".repeat(1000); 1000], ..Default::default() };
    let (mut all, mut rounds) = (vec![], 0);
    loop {
        let said = some_files("list", &given, all.len());
        assert!(serde_json::to_vec(&said).unwrap().len() < LIST);
        let Answer::Files { entries, more, .. } = said else { panic!("another answer") };
        all.extend(entries);
        rounds += 1;
        if !more {
            break;
        }
    }
    assert!(rounds > 1);
    assert_eq!(all, given.entries);
}

#[test]
fn a_stop_is_heard_while_the_other_pc_is_waited_for() {
    let t = Two::new(FILES);
    let there = t.there();
    let mut c = t.copy();
    // (Its app doesn't answer any more.)
    t.over.store(true, Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(50));
    let control = there.control.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        control.stop();
    });
    assert_eq!(run(&mut c, &there, &Control::default()), Err(End::Here(Stop::Stopped)));
    assert!(Path::new(&c.about().into).is_dir());
}
