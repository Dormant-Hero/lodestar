use super::super::beneath::drives::{self, CUT};
use super::super::edat::tests::made_up;
use super::super::journal::FULL;
use super::super::list::tests::{file, folder, link};
use super::*;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Everything below a folder: what is in each file, where each link leads.
fn tree(dir: &Path) -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    let mut left = vec![dir.to_path_buf()];
    while let Some(d) = left.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let (p, t) = (e.path(), e.file_type().unwrap());
            let what = if t.is_symlink() {
                format!("-> {}", std::fs::read_link(&p).unwrap().display())
            } else if t.is_dir() {
                left.push(p.clone());
                "folder".into()
            } else {
                std::fs::read_to_string(&p).unwrap()
            };
            all.insert(p.strip_prefix(dir).unwrap().to_str().unwrap().to_string(), what);
        }
    }
    all
}

struct Place {
    t: tempfile::TempDir,
    game: Vec<(Entry, String)>,
    main: &'static str,
    rom: bool,
}

/// `size` bytes that differ from one file to the next.
fn text(path: &str, size: usize) -> String {
    path.chars().cycle().zip(('a'..='z').cycle()).flat_map(|(a, b)| [a, b]).take(size).collect()
}

impl Place {
    /// The player has a game and an update already.
    fn new(game: Vec<Entry>, main: &'static str) -> Place {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("roms/updates")).unwrap();
        std::fs::write(t.path().join("roms/mine.iso"), "mine").unwrap();
        std::fs::write(t.path().join("roms/updates/mine.nsp"), "mine too").unwrap();
        let game = game.into_iter().map(|e| (e.clone(), text(&e.path, e.size() as usize))).collect();
        Place { t, game, main, rom: true }
    }

    fn data(&self) -> PathBuf {
        self.t.path().join("data")
    }

    fn roms(&self) -> PathBuf {
        self.t.path().join("roms")
    }

    fn about(&self) -> About {
        About {
            pc: 1,
            game: 5,
            name: "Quest".into(),
            into: self.roms(),
            main: self.main.into(),
            rom: self.rom,
            proton: None,
            saves: false,
            prefix: None,
        }
    }

    fn entries(&self) -> Vec<Entry> {
        self.game.iter().map(|(e, _)| e.clone()).collect()
    }

    fn start(&self) -> Result<Copy, Stop> {
        Copy::start(&self.data(), self.about(), self.entries())
    }

    fn go_on(&self) -> Result<Copy, Stop> {
        let all = Journal::all(&self.data());
        assert_eq!(all.len(), 1);
        Copy::go_on(&self.data(), &all[0].id, &mut |_| true)
    }

    fn piece(&self, w: Want) -> &[u8] {
        &self.game[w.file].1.as_bytes()[w.from as usize..][..w.size]
    }

    /// Up to `most` blocks; whether all is there.
    fn feed(&self, c: &mut Copy, most: usize) -> bool {
        for _ in 0..most {
            let Some(w) = c.next() else { return true };
            c.put(w, self.piece(w)).unwrap();
        }
        c.next().is_none()
    }

    fn all_of_it(&self, mut c: Copy) -> PathBuf {
        loop {
            self.feed(&mut c, usize::MAX);
            match c.finish() {
                Err(Stop::Again) => {}
                other => return other.unwrap(),
            }
        }
    }

    /// What the player had, and the game beside it.
    fn done(&self) -> BTreeMap<String, String> {
        let mut all = self.before();
        for (e, text) in &self.game {
            for a in Path::new(&e.path).ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()) {
                all.insert(a.to_str().unwrap().into(), "folder".into());
            }
            let what = match &e.what {
                What::File { .. } => text.clone(),
                What::Link(to) => format!("-> {to}"),
                What::Folder => "folder".into(),
            };
            all.insert(e.path.clone(), what);
        }
        all
    }

    fn before(&self) -> BTreeMap<String, String> {
        [("mine.iso", "mine"), ("updates", "folder"), ("updates/mine.nsp", "mine too")]
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .into()
    }

    fn nothing_remembered(&self) {
        let dir = self.data().join("sharing/copies");
        assert!(std::fs::read_dir(dir).map_or(0, |d| d.count()) == 0);
    }
}

/// A sheet with its tracks in a folder, an update among the player's, an empty file and an empty folder.
fn quest() -> Place {
    let game = vec![
        file("quest.cue", 10),
        file("disc/one.bin", 50),
        file("disc/more/two.bin", 32),
        file("updates/quest.nsp", 17),
        file("disc/empty", 0),
        folder("disc/none"),
        file("disc/three.bin", 20),
    ];
    Place::new(game, "quest.cue")
}

/// A PC game: a folder with a program, links, an empty file and an empty folder.
fn pc_game() -> Place {
    let program = Entry { path: "Quest/bin/quest".into(), what: What::File { size: 20, time: 7, program: true } };
    let game = vec![
        program,
        file("Quest/data/one.bin", 50),
        file("Quest/data/empty", 0),
        // (An emulated game's folders are told by such a name.)
        file("Quest/content/two.bin", 32),
        file("Quest/lib/libx.so.1", 17),
        link("Quest/lib/libx.so", "libx.so.1"),
        link("Quest/latest", "content/../data"),
        folder("Quest/none"),
    ];
    Place { rom: false, ..Place::new(game, "Quest/bin/quest") }
}

#[test]
fn a_game_is_copied_beside_what_is_there() {
    let p = quest();
    let mut c = p.start().unwrap();
    assert_eq!(c.progress(), (0, 129));
    p.feed(&mut c, 3);
    assert_eq!(c.progress(), (42, 129));
    let shown: Vec<String> = tree(&p.roms()).into_keys().filter(|k| !k.starts_with('.')).collect();
    assert_eq!(shown, p.before().into_keys().collect::<Vec<_>>(), "nothing shows before all is there");
    assert_eq!(c.finish(), Err(Stop::Again));
    assert_eq!(p.all_of_it(c), p.roms().join("quest.cue"));
    assert_eq!(tree(&p.roms()), p.done());
    let when = std::fs::metadata(p.roms().join("quest.cue")).unwrap().modified().unwrap();
    assert_eq!(when, SystemTime::UNIX_EPOCH + Duration::from_nanos(7));
    p.nothing_remembered();
}

#[test]
fn a_pc_game_comes_with_its_links_and_programs() {
    use std::os::unix::fs::PermissionsExt;
    let p = pc_game();
    assert_eq!(p.all_of_it(p.start().unwrap()), p.roms().join("Quest/bin/quest"));
    assert_eq!(tree(&p.roms()), p.done());
    let mode = |f: &str| std::fs::metadata(p.roms().join("Quest").join(f)).unwrap().permissions().mode();
    assert_eq!(mode("bin/quest") & 0o7100, 0o100, "it may be started, and nothing more");
    assert_eq!(mode("data/one.bin") & 0o7111, 0);
    p.nothing_remembered();
}

/// A drive without links or programs is told of before the first byte, and an emulated game doesn't need them.
#[test]
fn a_drive_that_cant_hold_a_pc_game_is_said() {
    for (keeps, stop) in [((false, true), Stop::NoLinks), ((true, false), Stop::NoPrograms)] {
        drives::KEEPS.set(keeps);
        let p = pc_game();
        assert_eq!(p.start().err(), Some(stop));
        assert_eq!(tree(&p.roms()), p.before());
        p.nothing_remembered();
        let p = quest();
        p.all_of_it(p.start().unwrap());
        assert_eq!(tree(&p.roms()), p.done());
    }
    drives::KEEPS.set((true, true));
}

/// Its folder has to be a new one, also when that is empty or came while the game was copied. Its own unfinished one
/// is no other: the copy goes on.
#[test]
fn a_pc_game_isnt_mixed_with_what_is_there() {
    for own in [None, Some("save.dat")] {
        let dir = |p: &Place| {
            std::fs::create_dir(p.roms().join("Quest")).unwrap();
            own.iter().for_each(|f| std::fs::write(p.roms().join("Quest").join(f), "the player's").unwrap());
            tree(&p.roms())
        };
        let taken = || Some(Stop::Taken("Quest".into()));
        let p = pc_game();
        let before = dir(&p);
        assert_eq!(p.start().err(), taken());
        assert_eq!(tree(&p.roms()), before);
        p.nothing_remembered();
        for n in [2, usize::MAX] {
            let p = pc_game();
            let mut c = p.start().unwrap();
            p.feed(&mut c, n);
            drop(c);
            let before = dir(&p).into_iter().filter(|(f, _)| !f.starts_with('.')).collect::<BTreeMap<_, _>>();
            assert_eq!(p.go_on().err(), taken());
            std::fs::rename(p.roms().join("Quest"), p.t.path().join("away")).unwrap();
            let c = p.go_on().unwrap();
            assert_eq!(c.progress().0, if n == 2 { 20 } else { 119 }, "nothing is got twice");
            std::fs::rename(p.t.path().join("away"), p.roms().join("Quest")).unwrap();
            let mut c = c;
            p.feed(&mut c, usize::MAX);
            assert_eq!(c.finish().err(), taken());
            c.cancel().unwrap();
            assert_eq!(tree(&p.roms()), before);
            p.nothing_remembered();
        }
    }
}

#[test]
fn a_pc_game_is_one_folder_with_a_program_in_it() {
    let p = pc_game();
    let start = |entries, main: &str| Copy::start(&p.data(), About { main: main.into(), ..p.about() }, entries).err();
    let odd = |o| Some(Stop::Odd(o));
    assert_eq!(start(vec![file("a", 1)], "a"), odd(Odd::NotAFolder));
    assert_eq!(start(vec![file("Q/a", 1), file("b", 1)], "Q/a"), odd(Odd::NotAFolder));
    for private in ["Q/.env", "Q/.ssh/id", "Q/cookies.sqlite", "Q/x/prod.keys"] {
        assert_eq!(start(vec![file("Q/a", 1), file(private, 1)], "Q/a"), odd(Odd::Private(private.into())));
    }
    for of_wine in ["Q/drive_c/x", "Q/pfx/Drive_C/windows/y", "Q/dosdevices/c"] {
        assert_eq!(start(vec![file("Q/a", 1), file(of_wine, 1)], "Q/a"), odd(Odd::Prefix(of_wine.into())));
    }
    let about = About { main: "Lodestar/a".into(), into: p.roms().join("Games"), ..p.about() };
    let among = Copy::start(&p.data(), about, vec![file("Lodestar/a", 1)]).err();
    assert_eq!(among, Some(Stop::Prefixes));
    assert_eq!(start(vec![file("Q/a", 1), link("l", "Q/a")], "Q/a"), odd(Odd::NotAFolder));
    assert_eq!(start(vec![file(".Q/a", 1)], ".Q/a"), odd(Odd::NotAFolder));
    // What starts it is a file of the game.
    for main in ["Q", "Q/b", "Q/l", ""] {
        assert_eq!(start(vec![file("Q/a", 1), link("Q/l", "a")], main), odd(Odd::Path(main.into())));
    }
    assert_eq!(tree(&p.roms()), p.before());
    p.nothing_remembered();
}

/// Cut after each block: what is there isn't got again.
#[test]
fn it_goes_on_after_a_cut_at_any_block() {
    let blocks = 1 + 4 + 2 + 2 + 2;
    for n in 0..=blocks {
        let p = quest();
        let mut c = p.start().unwrap();
        assert_eq!(p.feed(&mut c, n), n == blocks);
        let got = c.progress();
        drop(c);
        let mut c = p.go_on().unwrap();
        assert_eq!(c.progress(), got);
        assert!(p.feed(&mut c, blocks - n));
        p.all_of_it(c);
        assert_eq!(tree(&p.roms()), p.done());
        p.nothing_remembered();
    }
}

impl Place {
    fn id(&self) -> String {
        Journal::all(&self.data())[0].id.clone()
    }

    fn give_up(&self) -> Vec<String> {
        Copy::cancel_it(&self.data(), &self.id()).unwrap()
    }

    fn phase(&self) -> Phase {
        Journal::open(&self.data(), &self.id()).unwrap().1.phase
    }

    /// All of it was got, and it was cut at this step of putting it in its place. False: it came to its end.
    fn cut_placing(&self, step: usize) -> bool {
        let mut c = self.start().unwrap();
        self.feed(&mut c, usize::MAX);
        cut_at(step, move || drop(c.finish()))
    }
}

/// Whether `f` was cut off at this step.
fn cut_at(step: usize, f: impl FnOnce()) -> bool {
    CUT.set(Some(step));
    match catch_unwind(AssertUnwindSafe(f)) {
        // (Something else went wrong.)
        Err(e) if CUT.replace(None).is_some() => std::panic::resume_unwind(e),
        end => {
            CUT.set(None);
            end.is_err()
        }
    }
}

/// A game that is a folder.
fn folder_game() -> Place {
    Place::new(vec![file("Quest/PS3_GAME/a.bin", 20), file("Quest/b.bin", 3), folder("Quest/none")], "Quest")
}

/// … and whether two names of one file have the same number.
const DRIVES: [((bool, bool), bool); 4] =
    [((true, true), true), ((false, true), true), ((false, true), false), ((false, false), true)];

fn drive((can, same_number): ((bool, bool), bool)) {
    drives::CAN.set(can);
    drives::SAME_NUMBER.set(same_number);
}

/// Cut at each step of putting it in its place, then going on, or giving up, on each kind of drive.
#[test]
fn a_cut_while_it_is_put_in_its_place_leaves_a_whole_game_or_none() {
    for (can, new, give_up) in DRIVES
        .into_iter()
        .flat_map(|d| [quest as fn() -> Place, folder_game, pc_game].map(|n| (d, n)))
        .flat_map(|(d, n)| [false, true].map(|g| (d, n, g)))
    {
        drive(can);
        for step in 0.. {
            let p = new();
            let cut = p.cut_placing(step);
            let there = tree(&p.roms());
            if there.contains_key("quest.cue") {
                assert_eq!(there["disc/one.bin"], p.done()["disc/one.bin"], "what starts it comes last");
            }
            if !cut {
                assert_eq!(there, p.done());
                assert!(step > 6);
                break;
            }
            if give_up && p.phase() != Phase::Done {
                assert_eq!(p.give_up(), [""; 0]);
                assert_eq!(tree(&p.roms()), p.before(), "{can:?} cut {step}");
            } else if give_up {
                p.give_up();
                assert_eq!(tree(&p.roms()), p.done(), "{can:?} cut {step}: nothing was left to give up");
            } else {
                p.all_of_it(p.go_on().unwrap());
                assert_eq!(tree(&p.roms()), p.done(), "{can:?} cut {step}");
            }
            p.nothing_remembered();
        }
    }
    drive(DRIVES[0]);
}

#[test]
fn a_cut_while_it_begins_leaves_a_way_on_and_out() {
    for (new, give_up) in [quest as fn() -> Place, pc_game].into_iter().flat_map(|n| [(n, false), (n, true)]) {
        for step in 0.. {
            let p = new();
            if !cut_at(step, || drop(p.start())) {
                // (A PC game's also while the drive is tried.)
                assert_eq!(step, if p.rom { 3 } else { 5 });
                break;
            }
            if give_up || step == 0 {
                // (Without its hidden folder it could be another drive: it isn't begun there.)
                if step == 0 {
                    assert_eq!(p.go_on().err(), Some(Stop::NoFolder(p.roms())));
                }
                p.give_up();
                assert_eq!(tree(&p.roms()), p.before());
            } else {
                p.all_of_it(p.go_on().unwrap());
                assert_eq!(tree(&p.roms()), p.done());
            }
            p.nothing_remembered();
        }
    }
}

/// … also when half of it was in its place.
#[test]
fn giving_up_goes_on_after_a_cut() {
    let some =
        [(quest as fn() -> Place, None), (quest, Some(6)), (folder_game, Some(3)), (pc_game, None), (pc_game, Some(3))];
    for (new, half) in some {
        for step in 0.. {
            let p = new();
            if let Some(half) = half {
                assert!(p.cut_placing(half));
            } else {
                let mut c = p.start().unwrap();
                p.feed(&mut c, 4);
            }
            let id = p.id();
            if !cut_at(step, || drop(Copy::cancel_it(&p.data(), &id).unwrap())) {
                assert!(step > 3);
                break;
            }
            if !Journal::all(&p.data()).is_empty() {
                if p.phase() == Phase::GivingUp {
                    assert_eq!(p.go_on().err(), Some(Stop::GivenUp));
                }
                p.give_up();
            }
            assert_eq!(tree(&p.roms()), p.before(), "cut {step}");
            p.nothing_remembered();
        }
    }
}

/// Giving up was cut, and the player copied the same game there by hand before it goes on: that one stays.
#[test]
fn what_the_player_puts_there_before_giving_up_goes_on_stays() {
    for full in [0, usize::MAX] {
        for step in 0.. {
            let p = quest();
            assert!(p.cut_placing(6));
            let id = p.id();
            FULL.set(full);
            let cut = cut_at(step, || drop(Copy::cancel_it(&p.data(), &id).unwrap()));
            FULL.set(0);
            if !cut {
                assert!(step > 6);
                break;
            }
            let (path, one) = ("disc/one.bin", p.roms().join("disc/one.bin"));
            if one.exists() || Journal::all(&p.data()).is_empty() {
                continue;
            }
            std::fs::create_dir_all(one.parent().unwrap()).unwrap();
            std::fs::write(&one, text(path, 50)).unwrap();
            let time = SystemTime::UNIX_EPOCH + Duration::from_nanos(when(&p, path));
            File::options().write(true).open(&one).unwrap().set_modified(time).unwrap();
            p.give_up();
            let mut now = p.before();
            now.extend([("disc".into(), "folder".into()), (path.into(), text(path, 50))]);
            assert_eq!(tree(&p.roms()), now, "cut {step}, full {full}");
            p.nothing_remembered();
        }
    }
}

/// The time `path` has in the list.
fn when(p: &Place, path: &str) -> u64 {
    let What::File { time, .. } = p.game.iter().find(|(e, _)| e.path == path).unwrap().0.what else { panic!() };
    time as u64
}

/// The drive has no room for a line that it is given up, and that is cut: what is left of it is never taken for all.
#[test]
fn a_cut_on_a_full_drive_leaves_a_whole_game_or_none() {
    for (new, half) in [(quest as fn() -> Place, 6), (folder_game, 1), (folder_game, 3)] {
        for step in 0.. {
            let p = new();
            assert!(p.cut_placing(half));
            let id = p.id();
            FULL.set(usize::MAX);
            let cut = cut_at(step, || drop(Copy::cancel_it(&p.data(), &id).unwrap()));
            FULL.set(0);
            if !cut {
                assert_eq!(tree(&p.roms()), p.before());
                break;
            }
            if !Journal::all(&p.data()).is_empty() {
                match p.go_on() {
                    Ok(c) => {
                        p.all_of_it(c);
                        assert_eq!(tree(&p.roms()), p.done(), "cut {step}");
                    }
                    Err(e) => {
                        assert_eq!(e, Stop::NoFolder(p.roms()));
                        p.give_up();
                        assert_eq!(tree(&p.roms()), p.before(), "cut {step}");
                    }
                }
            }
            p.nothing_remembered();
        }
    }
}

/// … and its drive is pulled out meanwhile: the copy isn't forgotten while something of it is there.
#[test]
fn giving_up_on_a_full_drive_forgets_nothing() {
    for step in 0.. {
        let p = quest();
        p.feed(&mut p.start().unwrap(), 4);
        let id = p.id();
        FULL.set(usize::MAX);
        let cut = cut_at(step, || drop(Copy::cancel_it(&p.data(), &id).unwrap()));
        FULL.set(0);
        if !cut {
            break;
        }
        let away = p.t.path().join("away");
        std::fs::rename(p.roms(), &away).unwrap();
        std::fs::create_dir(p.roms()).unwrap();
        let left = tree(&away).keys().any(|k| k.starts_with(&format!("{}/", stage_name(&id))));
        if !Journal::all(&p.data()).is_empty() && Copy::cancel_it(&p.data(), &id).is_ok() {
            assert!(!left, "cut {step}");
        }
    }
}

/// Something tidied the hidden folder while the game waited to be put in its place.
#[test]
fn a_folder_with_a_file_missing_isnt_put_in_its_place() {
    let p = folder_game();
    assert!(p.cut_placing(1));
    assert_eq!(p.phase(), Phase::Placing);
    std::fs::remove_file(p.roms().join(stage_name(&p.id())).join("Quest/PS3_GAME/a.bin")).unwrap();
    let mut c = p.go_on().unwrap();
    assert_eq!(c.finish(), Err(Stop::Again));
    assert_eq!(c.progress(), (3, 23));
    p.all_of_it(c);
    assert_eq!(tree(&p.roms()), p.done());
}

/// The same file in the hidden folder and in its place (the player's, or a drive was pulled out half way): it stays,
/// and is named.
#[test]
fn the_same_file_in_both_places_stays_and_is_named() {
    for go_on in [false, true] {
        let p = quest();
        assert!(p.cut_placing(6));
        let stage = p.roms().join(stage_name(&p.id()));
        std::fs::create_dir_all(stage.join("disc")).unwrap();
        let (a, b) = (p.roms().join("disc/one.bin"), stage.join("disc/one.bin"));
        std::fs::copy(&a, &b).unwrap();
        let time = std::fs::metadata(&a).unwrap().modified().unwrap();
        File::options().write(true).open(&b).unwrap().set_modified(time).unwrap();
        if go_on {
            assert!(p.go_on().unwrap().finish().is_err());
        }
        assert_eq!(p.give_up(), ["disc/one.bin"]);
        let mut now = p.before();
        now.extend([("disc".into(), "folder".into()), ("disc/one.bin".into(), text("disc/one.bin", 50))]);
        assert_eq!(tree(&p.roms()), now);
        p.nothing_remembered();
    }
}

/// A list may not make a game out of a folder that is there: all that is in it could be copied as one then.
#[test]
fn nothing_is_put_into_a_folder_that_makes_it_a_game() {
    for name in ["title.tmd", "TMD.12", "EBOOT.PBP", "code/a.bin"] {
        let p = Place::new(vec![file("q.wua", 9), file(&format!("updates/{name}"), 9)], "q.wua");
        assert_eq!(p.start().err(), Some(Stop::Taken("updates".into())), "{name}");
        let p = Place::new(vec![file("q.wua", 9), file(name, 9)], "q.wua");
        assert!(matches!(p.start().err(), Some(Stop::Odd(Odd::NotARom(_)))), "{name}");
        // … in a folder of its own that is what it is.
        let p = Place::new(vec![file("q.wua", 9), file(&format!("updates/new/{name}"), 9)], "q.wua");
        p.all_of_it(p.start().unwrap());
        assert_eq!(tree(&p.roms()), p.done());
    }
}

/// A name was taken, half of the game goes back, and that is cut: it can still go on, or be given up.
#[test]
fn a_cut_while_it_goes_back_leaves_a_way_on_and_out() {
    for give_up in [false, true] {
        for step in 0.. {
            let p = quest();
            assert!(p.cut_placing(6));
            assert!(p.roms().join("disc/more/two.bin").exists());
            let taken = p.roms().join("quest.cue");
            std::fs::write(&taken, "the player's").unwrap();
            let mut c = p.go_on().unwrap();
            let cut = cut_at(step, || assert_eq!(c.finish(), Err(Stop::Taken("quest.cue".into()))));
            drop(c);
            if give_up {
                p.give_up();
                assert_eq!(std::fs::read_to_string(&taken).unwrap(), "the player's");
                std::fs::remove_file(taken).unwrap();
                assert_eq!(tree(&p.roms()), p.before(), "cut {step}");
            } else {
                std::fs::remove_file(taken).unwrap();
                p.all_of_it(p.go_on().unwrap());
                assert_eq!(tree(&p.roms()), p.done(), "cut {step}");
            }
            p.nothing_remembered();
            if !cut {
                assert!(step > 4);
                break;
            }
        }
    }
}

/// Half of it is in its place, and the player adds to that, changes it and replaces it: all of that is theirs.
#[test]
fn what_the_player_did_meanwhile_stays() {
    for give_up in [true, false] {
        let p = quest();
        assert!(p.cut_placing(6));
        let disc = p.roms().join("disc");
        std::fs::write(disc.join("save.srm"), "a save").unwrap();
        std::fs::write(disc.join("more/note"), "a note").unwrap();
        std::fs::write(disc.join("one.bin"), text("x", 50)).unwrap();
        std::fs::remove_file(disc.join("three.bin")).unwrap();
        std::os::unix::fs::symlink("save.srm", disc.join("three.bin")).unwrap();
        if give_up {
            assert_eq!(p.give_up(), ["disc/one.bin", "disc/three.bin"]);
        } else {
            std::fs::write(p.roms().join("quest.cue"), "mine").unwrap();
            assert_eq!(p.go_on().unwrap().finish(), Err(Stop::Taken("quest.cue".into())));
            std::fs::remove_file(p.roms().join("quest.cue")).unwrap();
            assert_eq!(p.go_on().err(), Some(Stop::Taken("disc/one.bin".into())));
            // (The way back was a while ago: they are named all the same.)
            assert_eq!(p.give_up(), ["disc/one.bin", "disc/three.bin"]);
        }
        let mut now = p.before();
        for (path, what) in [
            ("disc", "folder"),
            ("disc/more", "folder"),
            ("disc/save.srm", "a save"),
            ("disc/more/note", "a note"),
            ("disc/one.bin", &text("x", 50)),
            ("disc/three.bin", "-> save.srm"),
        ] {
            now.insert(path.into(), what.into());
        }
        assert_eq!(tree(&p.roms()), now);
        p.nothing_remembered();
    }
}

/// A folder of it was moved elsewhere and a link put there: nothing is followed, and giving up still works.
#[test]
fn a_link_in_the_place_of_what_was_put_there_is_the_players() {
    let p = quest();
    assert!(p.cut_placing(6));
    let away = p.t.path().join("away");
    std::fs::rename(p.roms().join("disc"), &away).unwrap();
    std::os::unix::fs::symlink(&away, p.roms().join("disc")).unwrap();
    let there = tree(&away);
    p.give_up();
    assert_eq!(tree(&away), there);
    p.nothing_remembered();
}

/// It was in its place, only the notes on it weren't gone yet: what the player does with it since is up to them.
#[test]
fn a_game_that_is_there_isnt_touched_again() {
    for give_up in [true, false] {
        let p = quest();
        let step = (0..).find(|s| {
            let p = quest();
            assert!(p.cut_placing(*s));
            p.phase() == Phase::Done
        });
        assert!(p.cut_placing(step.unwrap()));
        std::fs::remove_file(p.roms().join("updates/quest.nsp")).unwrap();
        let there = tree(&p.roms()).into_iter().filter(|(k, _)| !k.starts_with('.')).collect::<BTreeMap<_, _>>();
        if give_up {
            p.give_up();
        } else {
            p.go_on().unwrap().finish().unwrap();
        }
        assert_eq!(tree(&p.roms()), there);
        p.nothing_remembered();
    }
}

/// Giving up isn't said to be done before all of it is gone.
#[test]
fn what_cant_be_removed_isnt_forgotten() {
    use std::os::unix::fs::PermissionsExt;
    let p = quest();
    let mut c = p.start().unwrap();
    p.feed(&mut c, usize::MAX);
    let disc = p.roms().join(stage_name(c.id())).join("disc");
    let may = |mode| std::fs::set_permissions(&disc, std::fs::Permissions::from_mode(mode)).unwrap();
    may(0o500);
    assert!(matches!(c.cancel(), Err(Stop::Failed(_))));
    assert!(disc.join("one.bin").exists());
    assert_eq!(p.phase(), Phase::GivingUp);
    may(0o700);
    p.give_up();
    assert_eq!(tree(&p.roms()), p.before());
    p.nothing_remembered();
}

/// Cut at each step of taking a new list.
#[test]
fn a_cut_while_the_list_changes_leaves_nothing_behind() {
    for step in 0.. {
        let mut p = quest();
        let mut c = p.start().unwrap();
        p.feed(&mut c, usize::MAX);
        // A file is a folder now, a folder a file, and one went.
        p.game.retain(|(e, _)| !e.path.starts_with("disc/more"));
        p.game.retain(|(e, _)| e.path != "updates/quest.nsp" && e.path != "disc/one.bin");
        for new in [file("disc/more", 20), file("disc/one.bin/deep", 40)] {
            p.game.push((new.clone(), text("new", new.size() as usize)));
        }
        let entries = p.entries();
        let cut = cut_at(step, || c.relist(entries, "quest.cue".into()).unwrap());
        drop(c);
        let mut c = p.go_on().unwrap();
        c.relist(p.entries(), "quest.cue".into()).unwrap();
        p.all_of_it(c);
        assert_eq!(tree(&p.roms()), p.done(), "cut {step}");
        p.nothing_remembered();
        if !cut {
            assert!(step > 3);
            break;
        }
    }
}

/// A new list can't be taken: the copy is as it was, to the last byte.
#[test]
fn a_new_list_that_fails_changes_nothing() {
    let p = quest();
    let mut c = p.start().unwrap();
    p.feed(&mut c, 3);
    let got = c.progress();
    let new = vec![file("quest.cue", 10), file("large", 1 << 43)];
    assert!(matches!(c.relist(new, "quest.cue".into()), Err(Stop::Room(..))));
    assert_eq!(c.progress(), got);
    p.all_of_it(c);
    assert_eq!(tree(&p.roms()), p.done());
}

#[test]
fn what_changed_in_the_hidden_folder_is_got_again() {
    let p = quest();
    let mut c = p.start().unwrap();
    p.feed(&mut c, usize::MAX);
    let stage = p.roms().join(stage_name(c.id()));
    drop(c);
    let one = stage.join("disc/one.bin");
    let mut bytes = std::fs::read(&one).unwrap();
    bytes[20] ^= 1;
    std::fs::write(&one, bytes).unwrap();
    std::fs::write(stage.join("disc/more/two.bin"), "short").unwrap();
    std::fs::remove_file(stage.join("quest.cue")).unwrap();
    let c = p.go_on().unwrap();
    assert_eq!(c.progress(), (129 - 16 - 32 - 10, 129));
    p.all_of_it(c);
    assert_eq!(tree(&p.roms()), p.done());
    // … also when it goes while the copy is open.
    let p = quest();
    let mut c = p.start().unwrap();
    p.feed(&mut c, usize::MAX);
    std::fs::remove_file(p.roms().join(stage_name(c.id())).join("disc/one.bin")).unwrap();
    assert_eq!(c.finish(), Err(Stop::Again));
    assert_eq!(c.progress(), (79, 129));
    p.all_of_it(c);
    assert_eq!(tree(&p.roms()), p.done());
}

/// A link that was put in the place of one of its folders leads nowhere.
#[test]
fn a_link_in_the_hidden_folder_leads_nowhere() {
    let p = quest();
    let outside = p.t.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("one.bin"), "secret").unwrap();
    for n in [0, 1, 3] {
        let mut c = p.start().unwrap();
        p.feed(&mut c, n);
        let disc = p.roms().join(stage_name(c.id())).join("disc");
        let _ = std::fs::rename(&disc, p.t.path().join(format!("away{n}")));
        std::os::unix::fs::symlink(&outside, &disc).unwrap();
        let stopped = loop {
            let Some(w) = c.next() else { break c.finish().is_err() };
            if c.put(w, p.piece(w)).is_err() {
                break true;
            }
        };
        assert!(stopped);
        c.cancel().unwrap();
        assert_eq!(tree(&outside), BTreeMap::from([("one.bin".into(), "secret".into())]));
        assert_eq!(tree(&p.roms()), p.before());
    }
}

#[test]
fn a_name_that_is_taken_is_never_replaced() {
    for taken in ["quest.cue", "updates/quest.nsp", "disc"] {
        // Before …
        let p = quest();
        std::fs::write(p.roms().join(taken), "the player's").unwrap();
        let before = tree(&p.roms());
        assert_eq!(p.start().err(), Some(Stop::Taken(taken.into())));
        assert_eq!(tree(&p.roms()), before);
        p.nothing_remembered();
        // … and while it is copied.
        let p = quest();
        let mut c = p.start().unwrap();
        p.feed(&mut c, usize::MAX);
        std::fs::write(p.roms().join(taken), "the player's").unwrap();
        assert_eq!(c.finish(), Err(Stop::Taken(taken.into())));
        c.cancel().unwrap();
        assert_eq!(tree(&p.roms()), before);
        p.nothing_remembered();
        // … or while the copy waited: it says so before it gets the rest, and can still be given up.
        let p = quest();
        let mut c = p.start().unwrap();
        p.feed(&mut c, 2);
        drop(c);
        std::fs::write(p.roms().join(taken), "the player's").unwrap();
        assert_eq!(p.go_on().err(), Some(Stop::Taken(taken.into())));
        Copy::cancel_it(&p.data(), &Journal::all(&p.data())[0].id).unwrap();
        assert_eq!(tree(&p.roms()), before);
        p.nothing_remembered();
    }
}

/// Something takes a name when half of it is in its place: that goes back, and the copy waits as a whole.
#[test]
fn half_a_game_doesnt_stay() {
    for cut in 2..8 {
        let p = quest();
        let mut c = p.start().unwrap();
        p.feed(&mut c, usize::MAX);
        CUT.set(Some(cut));
        assert!(catch_unwind(AssertUnwindSafe(|| c.finish())).is_err());
        drop(c);
        if p.roms().join("quest.cue").exists() {
            continue;
        }
        std::fs::write(p.roms().join("quest.cue"), "the player's").unwrap();
        let mut c = p.go_on().unwrap();
        assert_eq!(c.finish(), Err(Stop::Taken("quest.cue".into())), "cut {cut}");
        let mut now = tree(&p.roms());
        now.retain(|k, _| !k.starts_with('.'));
        assert_eq!(now.remove("quest.cue").as_deref(), Some("the player's"));
        assert_eq!(now, p.before(), "cut {cut}");
        // The player moves it away: then it can go on.
        std::fs::remove_file(p.roms().join("quest.cue")).unwrap();
        assert_eq!(c.progress(), (129, 129));
        p.all_of_it(c);
        assert_eq!(tree(&p.roms()), p.done());
    }
}

#[test]
fn a_game_that_is_a_folder_isnt_mixed_with_another() {
    let p = Place::new(vec![file("Quest/PS3_GAME/a.bin", 5)], "Quest");
    std::fs::create_dir_all(p.roms().join("Quest/PS3_GAME")).unwrap();
    assert_eq!(p.start().err(), Some(Stop::Taken("Quest".into())));
    std::fs::remove_dir_all(p.roms().join("Quest")).unwrap();
    assert_eq!(p.all_of_it(p.start().unwrap()), p.roms().join("Quest"));
}

#[test]
fn giving_up_leaves_what_was_there() {
    for n in [0, 1, 4, usize::MAX] {
        let p = quest();
        let mut c = p.start().unwrap();
        p.feed(&mut c, n);
        c.cancel().unwrap();
        assert_eq!(tree(&p.roms()), p.before());
        p.nothing_remembered();
        // … also of a folder that was made for it.
        let deep = p.t.path().join("roms/snes/new");
        let about = About { into: deep.clone(), ..p.about() };
        let mut c = Copy::start(&p.data(), about, p.entries()).unwrap();
        p.feed(&mut c, n);
        assert!(deep.is_dir());
        drop(c);
        Copy::cancel_it(&p.data(), &Journal::all(&p.data())[0].id).unwrap();
        assert_eq!(tree(&p.roms()), p.before());
    }
}

#[test]
fn nothing_is_begun_that_cant_be_taken() {
    let p = quest();
    let start = |entries, main: &str, into: PathBuf| {
        Copy::start(&p.data(), About { into, main: main.into(), ..p.about() }, entries).err().unwrap()
    };
    let new = p.t.path().join("new/deep");
    assert_eq!(start(vec![file("../x", 1)], "../x", new.clone()), Stop::Odd(Odd::Path("../x".into())));
    assert_eq!(start(vec![file("a", 1)], "b", new.clone()), Stop::Odd(Odd::Path("b".into())));
    assert_eq!(start(vec![file("a", 1), link("l", "a")], "a", new.clone()), Stop::Odd(Odd::NotARom("l".into())));
    assert!(matches!(start(vec![file("a", 1 << 43)], "a", new.clone()), Stop::Room(need, _) if need > 1 << 43));
    assert_eq!(start(p.entries(), "quest.cue", "roms".into()), Stop::NoFolder("roms".into()));
    assert!(!p.t.path().join("new").exists());
    p.nothing_remembered();
}

/// The other PC's files changed meanwhile.
#[test]
fn a_file_that_changed_there_is_got_anew() {
    let mut p = quest();
    let mut c = p.start().unwrap();
    p.feed(&mut c, 7);
    assert_eq!(c.progress().0, 92);
    // One changed, one went, one is new, and all have other numbers.
    p.game.remove(0);
    p.game[0] = (
        Entry { path: "disc/one.bin".into(), what: What::File { size: 30, time: 8, program: false } },
        "another version of the track!!".into(),
    );
    p.game.insert(0, (file("quest.m3u", 4), "disc".into()));
    p.game.insert(0, (file("a new one", 40), text("new", 40)));
    c.relist(p.entries(), "quest.m3u".into()).unwrap();
    assert_eq!(c.progress(), (32, 40 + 4 + 30 + 32 + 17 + 20));
    drop(c);
    let c = p.go_on().unwrap();
    assert_eq!(c.progress().0, 32, "also after a cut");
    assert_eq!(p.all_of_it(c), p.roms().join("quest.m3u"));
    assert_eq!(tree(&p.roms()), p.done());
}

#[test]
fn a_new_list_is_checked_like_the_first() {
    let p = quest();
    let mut c = p.start().unwrap();
    p.feed(&mut c, 2);
    let with = |e: Entry| p.entries().into_iter().chain([e]).collect::<Vec<_>>();
    let main = || "quest.cue".to_string();
    assert!(matches!(c.relist(with(file("../x", 1)), main()), Err(Stop::Odd(_))));
    assert_eq!(c.relist(with(file("mine.iso", 1)), main()), Err(Stop::Taken("mine.iso".into())));
    assert_eq!(c.progress().0, 26, "and the copy is as it was");
    p.all_of_it(c);
    assert_eq!(tree(&p.roms()), p.done());
}

/// Given up, and the drive is pulled out at any moment of that: it isn't forgotten while something is there.
#[test]
fn giving_up_on_another_drive_forgets_nothing() {
    for half in [None, Some(6)] {
        for step in 0.. {
            let p = quest();
            if let Some(half) = half {
                assert!(p.cut_placing(half));
            } else {
                p.feed(&mut p.start().unwrap(), 4);
            }
            let id = p.id();
            if !cut_at(step, || drop(Copy::cancel_it(&p.data(), &id))) {
                assert!(step > 3);
                break;
            }
            let away = p.t.path().join("away");
            std::fs::rename(p.roms(), &away).unwrap();
            std::fs::create_dir(p.roms()).unwrap();
            let there = tree(&away);
            if !Journal::all(&p.data()).is_empty() {
                match Copy::cancel_it(&p.data(), &id) {
                    Err(e) => {
                        assert_eq!(e, Stop::NoFolder(p.roms()));
                        std::fs::remove_dir(p.roms()).unwrap();
                        std::fs::rename(&away, p.roms()).unwrap();
                        p.give_up();
                        assert_eq!(tree(&p.roms()), p.before(), "cut {step}");
                    }
                    // (Only the empty hidden folder may be left on it.)
                    Ok(_) => assert!(there.keys().all(|k| p.before().contains_key(k) || *k == stage_name(&id))),
                }
            }
            p.nothing_remembered();
        }
    }
}

/// A name that the drive can't hold ends it before anything is got; and one that turned up can be given up.
#[test]
fn a_name_too_long_for_the_drive_is_said_and_can_be_given_up() {
    let long = "x".repeat(150);
    let game = || Place::new(vec![file("Quest/a.bin", 20), file(&format!("Quest/{long}"), 20)], "Quest");
    drives::LONGEST.set(143);
    let p = game();
    assert_eq!(p.start().err(), Some(Stop::LongName(long.clone())));
    assert_eq!(tree(&p.roms()), p.before());
    p.nothing_remembered();
    drives::LONGEST.set(255);
    let p = game();
    p.feed(&mut p.start().unwrap(), 2);
    drives::LONGEST.set(143);
    p.give_up();
    drives::LONGEST.set(255);
    assert_eq!(tree(&p.roms()), p.before());
    p.nothing_remembered();
}

/// Nothing can be written down any more: giving up is what makes room.
#[test]
fn a_full_drive_can_be_given_up() {
    for half in [None, Some(3), Some(6)] {
        for for_good in [false, true] {
            let p = quest();
            if let Some(half) = half {
                assert!(p.cut_placing(half));
            } else {
                p.feed(&mut p.start().unwrap(), 4);
            }
            FULL.set(if for_good { usize::MAX } else { 1 });
            p.give_up();
            FULL.set(0);
            assert_eq!(tree(&p.roms()), p.before());
            p.nothing_remembered();
        }
    }
}

/// The player makes a folder of the game's name just before it is put there: the two aren't mixed.
#[test]
fn a_folder_that_came_before_the_games_isnt_filled() {
    for game in [folder_game as fn() -> Place, pc_game] {
        let step = (0..).find(|s| {
            let p = game();
            assert!(p.cut_placing(*s));
            !Journal::open(&p.data(), &p.id()).unwrap().1.placed.is_empty()
        });
        let p = game();
        assert!(p.cut_placing(step.unwrap()));
        assert!(!p.roms().join("Quest").exists());
        std::fs::create_dir(p.roms().join("Quest")).unwrap();
        std::fs::write(p.roms().join("Quest/own"), "mine").unwrap();
        assert_eq!(p.go_on().unwrap().finish(), Err(Stop::Taken("Quest".into())));
        p.give_up();
        let mut now = p.before();
        now.extend([("Quest".into(), "folder".into()), ("Quest/own".into(), "mine".into())]);
        assert_eq!(tree(&p.roms()), now);
    }
}

/// On a drive where a name has to be taken with an empty file: the player's own empty one stays.
#[test]
fn the_players_empty_file_stays() {
    for can in DRIVES {
        drive(can);
        let p = quest();
        let mut c = p.start().unwrap();
        p.feed(&mut c, usize::MAX);
        let step = (0..).find(|s| {
            let p = quest();
            p.cut_placing(*s);
            Journal::open(&p.data(), &p.id()).unwrap().1.placed.iter().any(|f| f == "quest.cue")
        });
        assert!(cut_at(step.unwrap(), || drop(c.finish())));
        drop(c);
        std::fs::write(p.roms().join("quest.cue"), "").unwrap();
        assert_eq!(p.go_on().unwrap().finish(), Err(Stop::Taken("quest.cue".into())), "{can:?}");
        p.give_up();
        let mut now = p.before();
        now.insert("quest.cue".into(), String::new());
        assert_eq!(tree(&p.roms()), now, "{can:?}");
    }
    drive(DRIVES[0]);
}

/// However often the list changes: only what the last one had besides is remembered.
#[test]
fn what_is_gone_is_forgotten_once_it_is_removed() {
    let p = quest();
    let mut c = p.start().unwrap();
    for n in 0..20 {
        c.relist(vec![file("quest.cue", 10), file(&format!("part {n}"), 20)], "quest.cue".into()).unwrap();
        assert!(Journal::all(&p.data())[0].gone.len() <= p.game.len());
        assert!(c.journal.head.gone.is_empty());
    }
    c.cancel().unwrap();
    assert_eq!(tree(&p.roms()), p.before());
}

/// Its drive isn't plugged in: an empty folder is in its place.
#[test]
fn it_isnt_begun_anew_in_another_folder() {
    let p = quest();
    let mut c = p.start().unwrap();
    p.feed(&mut c, 3);
    let id = c.id().to_string();
    drop(c);
    let away = p.t.path().join("away");
    std::fs::rename(p.roms(), &away).unwrap();
    for empty in [false, true] {
        if empty {
            std::fs::create_dir(p.roms()).unwrap();
        }
        assert_eq!(p.go_on().err(), Some(Stop::NoFolder(p.roms())));
        assert_eq!(Copy::cancel_it(&p.data(), &id), Err(Stop::NoFolder(p.roms())));
    }
    assert!(tree(&p.roms()).is_empty());
    std::fs::remove_dir(p.roms()).unwrap();
    std::fs::rename(&away, p.roms()).unwrap();
    p.all_of_it(p.go_on().unwrap());
    assert_eq!(tree(&p.roms()), p.done());
}

#[test]
fn only_what_was_asked_for_is_written() {
    let p = quest();
    let mut c = p.start().unwrap();
    let w = c.next().unwrap();
    for (w, bytes) in [
        (w, vec![0; w.size - 1]),
        (w, vec![0; w.size + 1]),
        (Want { from: 1, ..w }, vec![0; w.size]),
        (Want { file: 1, ..w }, vec![0; w.size]),
        (Want { file: 99, ..w }, vec![0; w.size]),
    ] {
        assert!(c.put(w, &bytes).is_err());
    }
    assert_eq!(c.progress().0, 0);
    p.all_of_it(c);
}

/// Several games keep their updates in one folder: only this game's are put there, and only they go again. The
/// others' are the very same files, untouched.
#[test]
fn a_folder_that_games_share_keeps_the_other_games_files() {
    use std::os::unix::fs::MetadataExt;
    let ids = |p: &Place| {
        ["mine.nsp", "dlc/other.nsp"].map(|f| {
            let m = std::fs::metadata(p.roms().join("updates").join(f)).unwrap();
            (m.ino(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec(), m.len())
        })
    };
    let shared = |p: &Place| {
        let dir = p.roms().join("updates");
        std::fs::create_dir_all(dir.join("dlc")).unwrap();
        std::fs::write(dir.join("dlc/other.nsp"), "another game's").unwrap();
        (tree(&p.roms()), ids(p))
    };
    let new = |own: &'static str| {
        Place::new(vec![file(own, 20), file("updates/a.nsp", 17), file("updates/dlc/b.nsp", 40)], own)
    };
    let same = |p: &Place, before| assert_eq!(ids(p), before);
    // Put in its place …
    let p = new("quest.nsp");
    let (mut before, others) = shared(&p);
    p.all_of_it(p.start().unwrap());
    same(&p, others);
    for (e, text) in &p.game {
        before.insert(e.path.clone(), text.clone());
    }
    assert_eq!(tree(&p.roms()), before);
    // … cut at any step and given up, or stopped by a name that was taken meanwhile.
    for cut in 0..9 {
        let p = new("quest.nsp");
        let (before, others) = shared(&p);
        let mut c = p.start().unwrap();
        p.feed(&mut c, usize::MAX);
        CUT.set(Some(cut));
        assert!(catch_unwind(AssertUnwindSafe(|| c.finish())).is_err());
        drop(c);
        same(&p, others);
        Copy::cancel_it(&p.data(), &Journal::all(&p.data())[0].id).unwrap();
        same(&p, others);
        assert_eq!(tree(&p.roms()), before, "cut {cut}");
    }
    let p = new("quest.nsp");
    let (mut before, others) = shared(&p);
    let mut c = p.start().unwrap();
    p.feed(&mut c, usize::MAX);
    std::fs::write(p.roms().join("updates/dlc/b.nsp"), "the player's").unwrap();
    assert_eq!(c.finish(), Err(Stop::Taken("updates/dlc/b.nsp".into())));
    c.cancel().unwrap();
    same(&p, others);
    before.insert("updates/dlc/b.nsp".into(), "the player's".into());
    assert_eq!(tree(&p.roms()), before);
}

/// The other PC shows what is in such a file only by sending it: it is looked at before the game gets to its place.
#[test]
fn an_edat_that_needs_a_licence_isnt_taken() {
    let (free, licensed) = (made_up(3, "XX0000"), made_up(2, "XX0000"));
    let p = Place::new(vec![file("Q/a.edat", free.len() as u64), file("Q/EBOOT.BIN", 9)], "Q");
    let before = tree(&p.roms());
    let mut c = Copy::start(&p.data(), p.about(), p.entries()).unwrap();
    let feed = |c: &mut Copy, edat: &[u8]| {
        while let Some(w) = c.next() {
            let from = w.from as usize;
            let bytes = if w.file == 0 { &edat[from..from + w.size] } else { &b"the game!"[..] };
            c.put(w, bytes).unwrap();
        }
    };
    feed(&mut c, &licensed);
    assert_eq!(c.finish(), Err(Stop::Odd(Odd::NotARom("Q/a.edat".into()))));
    assert!(!p.roms().join("Q").exists() && before.keys().all(|f| p.roms().join(f).exists()));
    // Tried again, it is asked for anew.
    assert_eq!(c.next().map(|w| (w.file, w.from)), Some((0, 0)));
    feed(&mut c, &free);
    assert_eq!(std::fs::read(c.finish().unwrap().join("a.edat")).unwrap(), free);
}
