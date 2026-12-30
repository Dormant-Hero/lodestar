//! Copying from start to end, or until something is in the way: then it says what, and the same can be called again
//! later. What is there stays.

use super::list::What;
use super::take::{Copy, Stop, Want};
use crate::model::GameId;
use crate::saves::received::No;
use crate::sharing::service::{Asker, Listed, Not, Piece};
use crossbeam_channel::{Receiver, RecvTimeoutError};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// So often in a row the files there may be other ones before it is given up for now.
const VAIN: usize = 5;
/// … and so often there may be a new list in one go, however much was got in between.
const LISTS: usize = 50;
/// How soon a stop is heard while the other PC is waited for.
const HEAR: Duration = Duration::from_millis(100);

#[derive(Default)]
struct Shared {
    bytes: AtomicU64,
    of: AtomicU64,
    stop: AtomicBool,
    fewer: AtomicBool,
}

/// How far a copy is, and whether it is still wanted. Shared between its thread and the app.
#[derive(Clone, Default)]
pub struct Control(Arc<Shared>);

impl Control {
    /// (bytes, of)
    pub fn now(&self) -> (u64, u64) {
        (self.0.bytes.load(Ordering::Relaxed), self.0.of.load(Ordering::Relaxed))
    }

    pub fn stop(&self) {
        self.0.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.0.stop.load(Ordering::Relaxed)
    }

    /// The player wants the game without the files of [`End::Fewer`].
    pub fn take_fewer(&self) {
        self.0.fewer.store(true, Ordering::Relaxed);
    }

    pub fn at(&self, (bytes, of): (u64, u64)) {
        self.0.bytes.store(bytes, Ordering::Relaxed);
        self.0.of.store(of, Ordering::Relaxed);
    }
}

/// What is in the way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// … here,
    Here(Stop),
    /// … or there. (`No::Running`: a game is played there.)
    There(Not),
    /// These files of the game aren't there any more, a disc for example: only the player can say whether it is to be
    /// had without them ([`Control::take_fewer`]).
    Fewer(Vec<String>),
}

impl From<Stop> for End {
    fn from(s: Stop) -> End {
        End::Here(s)
    }
}

/// The PC that has the game.
pub trait Source {
    fn files(&self) -> Result<Listed, End>;
    /// Pieces of the game as `list` says it is, up to the first that doesn't come.
    fn pieces(&self, list: &str, wants: Vec<Want>) -> Result<Vec<Piece>, End>;
}

/// `game` on a paired PC.
pub struct There {
    pub asker: Asker,
    pub game: GameId,
    pub control: Control,
}

impl There {
    fn wait<T>(&self, said: &Receiver<Result<T, Not>>) -> Result<T, End> {
        loop {
            match said.recv_timeout(HEAR) {
                Ok(said) => return said.map_err(End::There),
                Err(RecvTimeoutError::Timeout) if self.control.stopped() => return Err(End::Here(Stop::Stopped)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(End::There(Not::Connected)),
            }
        }
    }
}

impl Source for There {
    fn files(&self) -> Result<Listed, End> {
        self.wait(&self.asker.files_to_copy(self.game))
    }

    fn pieces(&self, list: &str, wants: Vec<Want>) -> Result<Vec<Piece>, End> {
        self.wait(&self.asker.pieces(list.into(), wants))
    }
}

/// Get what is missing and put the game in its place: the way to what starts it.
pub fn run(copy: &mut Copy, from: &impl Source, control: &Control) -> Result<PathBuf, End> {
    // The other PC only reads files of a list it told of on this very connection.
    let mut told: Option<String> = None;
    let mut lists = 0;
    copy.has_room()?;
    let (mut vain, mut again) = (0, 0);
    loop {
        control.at(copy.progress());
        if control.stopped() {
            return Err(Stop::Stopped.into());
        }
        if vain > VAIN || again > VAIN || lists > LISTS {
            return Err(Stop::Failed("the game's files keep changing".into()).into());
        }
        let wants = copy.wants();
        if wants.is_empty() {
            match copy.finish() {
                // (Counted by itself: what is got again each time and lost again each time isn't an end.)
                Err(Stop::Again) => again += 1,
                other => return Ok(other?),
            }
            continue;
        }
        let Some(list) = &told else {
            let now = from.files()?;
            if now.entries != copy.entries() || now.main != copy.about().main {
                lists += 1;
                let there: HashSet<&str> = now.entries.iter().map(|e| e.path.as_str()).collect();
                let files = copy.entries().iter().filter(|e| e.what != What::Folder).map(|e| &e.path);
                let gone: Vec<String> = files.filter(|p| !there.contains(p.as_str())).cloned().collect();
                if !gone.is_empty() && !control.0.fewer.load(Ordering::Relaxed) {
                    return Err(End::Fewer(gone));
                }
                copy.relist(now.entries, now.main)?;
                // (Said of these. What goes later is asked about again.)
                control.0.fewer.store(false, Ordering::Relaxed);
            }
            told = Some(now.list);
            continue;
        };
        for (want, piece) in wants.iter().zip(from.pieces(list, wants.clone())?) {
            match piece {
                Ok(Some(bytes)) => {
                    copy.put(*want, &bytes)?;
                    vain = 0;
                }
                Ok(None) | Err(Not::No(No::NotThere)) => {
                    told = None;
                    vain += 1;
                }
                Err(not) => return Err(End::There(not)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::journal::About;
    use super::super::list::tests::file;
    use super::super::list::{Entry, Odd};
    use super::*;
    use std::cell::{Cell, RefCell};

    /// A PC whose files the test changes.
    struct Fake {
        files: RefCell<Vec<(Entry, String)>>,
        /// Its list is from before the last change.
        stale: Cell<bool>,
        asked: Cell<usize>,
        rounds: Cell<usize>,
        /// It has one more file each time it is asked.
        new: Cell<bool>,
        /// What it says at the piece of this number.
        says: RefCell<Vec<(usize, Piece)>>,
        control: Control,
    }

    impl Fake {
        fn new(files: &[(&str, &str)]) -> Fake {
            let f = Fake {
                files: RefCell::default(),
                stale: Cell::new(true),
                asked: Cell::new(0),
                rounds: Cell::new(0),
                new: Cell::new(false),
                says: RefCell::default(),
                control: Control::default(),
            };
            f.now(files);
            f
        }

        fn now(&self, files: &[(&str, &str)]) {
            *self.files.borrow_mut() = files.iter().map(|(p, t)| (file(p, t.len() as u64), t.to_string())).collect();
            self.stale.set(true);
        }

        fn copy(&self, t: &tempfile::TempDir) -> Copy {
            let about = About {
                pc: 1,
                game: 5,
                name: "Q".into(),
                into: t.path().join("roms"),
                main: "q".into(),
                rom: true,
                proton: None,
                saves: false,
                prefix: None,
            };
            Copy::start(&t.path().join("data"), about, self.files.borrow().iter().map(|f| f.0.clone()).collect())
                .unwrap()
        }
    }

    impl Source for Fake {
        fn files(&self) -> Result<Listed, End> {
            self.stale.set(false);
            if self.new.get() {
                let mut files = self.files.borrow_mut();
                let name = format!("more {}", files.len());
                files.push((file(&name, 1), "m".into()));
            }
            let entries = self.files.borrow().iter().map(|f| f.0.clone()).collect();
            Ok(Listed { list: "l".into(), entries, main: "q".into(), ..Default::default() })
        }

        fn pieces(&self, _: &str, wants: Vec<Want>) -> Result<Vec<Piece>, End> {
            self.rounds.set(self.rounds.get() + 1);
            let mut all = vec![];
            for w in wants {
                all.push(self.piece(w));
                if !matches!(all.last(), Some(Ok(Some(_)))) {
                    break;
                }
            }
            Ok(all)
        }
    }

    impl Fake {
        fn piece(&self, w: Want) -> Piece {
            self.asked.set(self.asked.get() + 1);
            let mut says = self.says.borrow_mut();
            if let Some(n) = says.iter().position(|(at, _)| *at == self.asked.get()) {
                return says.remove(n).1;
            }
            if self.stale.get() {
                return Ok(None);
            }
            Ok(Some(self.files.borrow()[w.file].1.as_bytes()[w.from as usize..][..w.size].to_vec()))
        }
    }

    const LONG: &str = "forty bytes of a game, in three blocks.";

    fn read(t: &tempfile::TempDir, f: &str) -> String {
        std::fs::read_to_string(t.path().join("roms").join(f)).unwrap()
    }

    #[test]
    fn a_game_comes_over_and_the_progress_is_told() {
        let t = tempfile::tempdir().unwrap();
        let there = Fake::new(&[("q", LONG), ("r", "short")]);
        assert_eq!(run(&mut there.copy(&t), &there, &there.control), Ok(t.path().join("roms/q")));
        assert_eq!((read(&t, "q").as_str(), read(&t, "r").as_str()), (LONG, "short"));
        assert_eq!(there.control.now(), (44, 44));
        assert_eq!(there.asked.get(), 4);
    }

    /// Small files are asked for together, up to a block. What came before one that doesn't is kept.
    #[test]
    fn many_small_files_come_at_once() {
        for says in [None, Some(Ok(None)), Some(Err(Not::No(No::Running)))] {
            let t = tempfile::tempdir().unwrap();
            let there = Fake::new(&[("q", "quest"), ("a", "1"), ("b", "22"), ("c", "333"), ("d", "4444"), ("e", LONG)]);
            let mut copy = there.copy(&t);
            there.says.borrow_mut().extend(says.clone().map(|s| (3, s)));
            let end = run(&mut copy, &there, &there.control);
            if let Some(Err(not)) = &says {
                assert_eq!((end, copy.progress().0), (Err(End::There(not.clone())), 6));
                run(&mut copy, &there, &there.control).unwrap();
            }
            let again = usize::from(says.is_some());
            assert_eq!((there.asked.get(), there.rounds.get()), (8 + again, 4 + again));
            for (e, text) in &*there.files.borrow() {
                assert_eq!(read(&t, &e.path), *text);
            }
        }
    }

    /// Whatever is in the way says so; called again, it goes on from there.
    #[test]
    fn it_goes_on_after_what_was_in_the_way() {
        for says in [Not::Connected, Not::No(No::Running), Not::No(No::Off)] {
            let t = tempfile::tempdir().unwrap();
            let there = Fake::new(&[("q", LONG)]);
            there.says.borrow_mut().push((2, Err(says.clone())));
            let mut copy = there.copy(&t);
            assert_eq!(run(&mut copy, &there, &there.control), Err(End::There(says)));
            assert_eq!(copy.progress().0, 16);
            assert!(run(&mut copy, &there, &there.control).is_ok());
            assert_eq!((there.asked.get(), read(&t, "q").as_str()), (4, LONG));
        }
    }

    #[test]
    fn files_that_change_there_are_got_as_they_are_now() {
        let t = tempfile::tempdir().unwrap();
        let there = Fake::new(&[("q", LONG), ("r", "short")]);
        let mut copy = there.copy(&t);
        let w = copy.next().unwrap();
        copy.put(w, &LONG.as_bytes()[..w.size]).unwrap();
        there.now(&[("new", "file"), ("q", LONG), ("r", "longer now")]);
        run(&mut copy, &there, &there.control).unwrap();
        assert_eq!((read(&t, "new"), read(&t, "q"), read(&t, "r")), ("file".into(), LONG.into(), "longer now".into()));
        assert_eq!(there.asked.get(), 4, "what was there wasn't asked for again");
    }

    /// A disc went while the game was copied: it isn't done without it unless the player says so.
    #[test]
    fn a_game_that_got_smaller_there_is_asked_about() {
        let t = tempfile::tempdir().unwrap();
        let there = Fake::new(&[("q", LONG), ("disc 2", "the second disc"), ("disc 3", "the third")]);
        let mut copy = there.copy(&t);
        there.now(&[("q", LONG), ("disc 3", "the third")]);
        for _ in 0..2 {
            assert_eq!(run(&mut copy, &there, &there.control), Err(End::Fewer(vec!["disc 2".into()])));
            assert_eq!(copy.entries().len(), 3);
        }
        there.control.take_fewer();
        // Another one goes after that: that is asked about too.
        there.says.borrow_mut().push((1, Err(Not::Connected)));
        assert_eq!(run(&mut copy, &there, &there.control), Err(End::There(Not::Connected)));
        there.now(&[("q", LONG)]);
        assert_eq!(run(&mut copy, &there, &there.control), Err(End::Fewer(vec!["disc 3".into()])));
        there.control.take_fewer();
        run(&mut copy, &there, &there.control).unwrap();
        assert_eq!(read(&t, "q"), LONG);
        assert!(!t.path().join("roms/disc 2").exists() && !t.path().join("roms/disc 3").exists());
    }

    #[test]
    fn a_file_that_never_stays_the_same_ends_it() {
        let t = tempfile::tempdir().unwrap();
        let there = Fake::new(&[("q", LONG)]);
        there.says.borrow_mut().extend((1..100).map(|n| (n, Ok(None))));
        assert!(matches!(run(&mut there.copy(&t), &there, &there.control), Err(End::Here(Stop::Failed(_)))));
    }

    /// … also when some of it comes each time. The same list, only told anew, is no reason to end.
    #[test]
    fn a_list_that_is_always_new_ends_it() {
        for new in [true, false] {
            let t = tempfile::tempdir().unwrap();
            let there = Fake::new(&[("q", &LONG.repeat(60))]);
            there.new.set(new);
            there.says.borrow_mut().extend((1..400).filter(|n| n % 2 == 0).map(|n| (n, Ok(None))));
            let end = run(&mut there.copy(&t), &there, &there.control);
            assert_eq!(matches!(end, Err(End::Here(Stop::Failed(_)))), new, "{end:?}");
            assert_eq!(end.is_ok(), !new);
        }
    }

    #[test]
    fn a_stop_is_heard_and_a_new_list_is_checked() {
        let t = tempfile::tempdir().unwrap();
        let there = Fake::new(&[("q", LONG)]);
        let mut copy = there.copy(&t);
        there.control.stop();
        assert_eq!(run(&mut copy, &there, &there.control), Err(End::Here(Stop::Stopped)));
        assert_eq!(there.asked.get(), 0);
        for bad in ["../x", "prod.keys"] {
            there.now(&[("q", LONG), (bad, "1")]);
            let end = run(&mut copy, &there, &Control::default());
            assert!(matches!(&end, Err(End::Here(Stop::Odd(Odd::Path(p) | Odd::NotARom(p)))) if p == bad), "{end:?}");
        }
    }
}
