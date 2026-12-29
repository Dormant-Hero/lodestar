//! Two made-up PCs: what one sends, and what the other does with it.

use super::*;
use crate::saves::archive::GameRef;
use crate::saves::manifest::{Data, Entry, FileEntry, When};
use crate::saves::received::note::Doubt;
use crate::saves::rules::Keep;
use crossbeam_channel::bounded;
use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt;

struct Pc {
    _t: tempfile::TempDir,
    home: PathBuf,
    ctx: Ctx,
    game: GameInfo,
    running: Mutex<HashSet<GameId>>,
    /// What it notes of the other one.
    note: RefCell<Option<Note>>,
}

/// The made-up save list both have.
fn list() -> Manifest {
    let file = |path: &str, tag: &str, os: &str| FileEntry {
        path: path.into(),
        tags: vec![tag.into()],
        when: vec![When { os: Some(os.into()), store: None }],
    };
    let entry = |name: &str, files: Vec<FileEntry>| Entry { name: name.into(), files, ..Default::default() };
    Manifest::new(Data {
        games: vec![entry(
            "Made-up Quest",
            vec![
                file("<xdgData>/madeup", "save", "linux"),
                file("<xdgData>/madeup-more", "save", "linux"),
                file("<xdgData>/madeup/video.cfg", "config", "linux"),
                file("<winLocalAppData>/MadeUp", "save", "windows"),
            ],
        )],
        ..Default::default()
    })
}

fn put(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::File::options().write(true).open(p).unwrap().set_modified(old).unwrap();
}

fn pc(id: &str) -> Pc {
    let t = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(t.path()).unwrap();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let ctx = Ctx {
        folder: root.join("backups"),
        chosen: false,
        limits: Arc::new(Mutex::new(Limits { keep: Keep::Last(10), ..Default::default() })),
        paths: crate::config::Paths {
            home: home.clone(),
            config_dir: root.join("config"),
            data_dir: root.join("data"),
            cache_dir: root.join("cache"),
        },
        scan: Default::default(),
        online: false,
        cloud_backed: vec![],
        turn: None,
    };
    // (Its number in the launcher is another on each PC.)
    let game = GameInfo {
        id: 7,
        game: GameRef { source: "manual".into(), source_id: id.into(), name: "Made-up Quest".into() },
        names: vec!["Made-up Quest".into()],
        windows: Some(false),
        ..Default::default()
    };
    Pc { _t: t, home, ctx, game, running: Default::default(), note: RefCell::default() }
}

impl Pc {
    fn saves(&self) -> PathBuf {
        self.home.join(".local/share/madeup")
    }

    fn save(&self, name: &str, text: &str) {
        put(&self.saves().join(name), text);
    }

    fn all(&self) -> BTreeMap<String, String> {
        fn walk(d: &Path, at: &Path, out: &mut BTreeMap<String, String>) {
            for e in fs::read_dir(d).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    walk(&e.path(), at, out);
                } else {
                    let name = e.path().strip_prefix(at).unwrap().to_str().unwrap().to_string();
                    out.insert(name, fs::read_to_string(e.path()).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.saves(), &self.saves(), &mut out);
        out
    }

    fn ask<T>(&self, what: impl FnOnce(Sender<T>) -> What) -> T {
        let (reply, got) = bounded(1);
        let mut list = Some((self.ctx.paths.cache_dir.clone(), list()));
        let ask = Ask { game: self.game.clone(), what: what(reply) };
        do_job(&self.ctx, Job::ForPc(Box::new(ask)), &mut list, &self.running, &|_| {}, &|| false);
        got.try_recv().expect("an answer")
    }

    fn make(&self) -> Result<Made, No> {
        let dir = self.ctx.paths.data_dir.join("sharing/to");
        self.ask(|reply| What::Make { dir, known: None, reply }).map(Option::unwrap)
    }

    /// What `other` made, as it arrives here.
    fn came(&self, made: &Made) -> Came {
        let zip = self.ctx.paths.data_dir.join(format!("sharing/from/1/{}.zip", made.sha));
        fs::create_dir_all(zip.parent().unwrap()).unwrap();
        fs::copy(&made.zip, &zip).unwrap();
        Came { zip, state: made.state.clone(), held: made.held.clone(), note: self.note.borrow().clone() }
    }

    fn compare(&self, came: &Came) -> Result<Compared, Cant> {
        self.ask(|reply| What::Compare { came: came.clone(), reply })
    }

    fn take(&self, came: &Came, shown: &str, asked: bool, ready: Ready) -> Result<Taken, Cant> {
        self.ask(|reply| What::Take { came: came.clone(), shown: shown.into(), asked, ready, reply })
    }

    /// Get `other`'s saves as the app does, both noting it. Err: asked.
    fn get(&self, other: &Pc, asked: bool) -> Result<Taken, Stand> {
        let made = other.make().unwrap();
        let came = self.came(&made);
        let c = self.compare(&came).unwrap();
        if !asked && c.stand != Stand::Newer && c.stand != Stand::Equal {
            return Err(c.stand);
        }
        let taken = self.take(&came, &c.shown, asked, Arc::new(|| Ok(()))).unwrap();
        let next = |n: &RefCell<Option<Note>>, mine: &BTreeMap<String, Mine>, theirs: &State| {
            let after = Note::next(n.borrow().as_ref(), mine.clone(), theirs.clone(), 3, 1);
            *n.borrow_mut() = Some(after);
        };
        next(&self.note, &taken.mine, &taken.theirs);
        next(&other.note, &made.mine, &taken.state);
        Ok(taken)
    }

    fn undos(&self) -> Vec<Backup> {
        store::list_game(&self.ctx.folder, &self.game.game, &self.game.split)
    }
}

fn saves(of: &[(&str, &str)]) -> BTreeMap<String, String> {
    of.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn saves_go_back_and_forth_and_follow_the_play() {
    let (desk, lap) = (pc("4"), pc("12"));
    desk.save("auto_40.sav", "forty");
    desk.save("slot.sav", "one");
    desk.save("video.cfg", "desk's screen");
    // A PC with none yet: taken without a question, but never the settings.
    let t = lap.get(&desk, false).unwrap();
    assert_eq!((t.restored.written, t.restored.undo), (2, None));
    assert_eq!(lap.all(), saves(&[("auto_40.sav", "forty"), ("slot.sav", "one")]));
    assert_eq!(lap.get(&desk, false).unwrap().restored.written, 0, "in step");
    // Played on the laptop, which names its files on: they don't mix, and the settings stay.
    lap.save("slot.sav", "two");
    lap.save("auto_57.sav", "fifty-seven");
    fs::remove_file(lap.saves().join("auto_40.sav")).unwrap();
    assert_eq!(lap.get(&desk, false).unwrap_err(), Stand::NothingNewer(true));
    let t = desk.get(&lap, false).unwrap();
    assert_eq!((t.restored.written, t.restored.put_away), (2, 1));
    let played = saves(&[("auto_57.sav", "fifty-seven"), ("slot.sav", "two"), ("video.cfg", "desk's screen")]);
    assert_eq!(desk.all(), played);
    // All that was there before is in one backup.
    let undo = archive::verify(&t.restored.undo.unwrap()).unwrap();
    assert_eq!((undo.files.len(), undo.kind), (3, Kind::BeforeRestore));
    // Then on both.
    desk.save("slot.sav", "three, here");
    lap.save("slot.sav", "three, there");
    let before = desk.all();
    assert_eq!(desk.get(&lap, false).unwrap_err(), Stand::Ask(vec![Doubt::BothChanged]));
    assert_eq!(desk.all(), before, "asking changes nothing");
    desk.get(&lap, true).unwrap();
    assert_eq!(desk.all()["slot.sav"], "three, there");
    assert!(desk.undos().iter().any(|b| !b.may_go), "what the player gave up is kept for good");
    assert!(desk.undos().iter().all(|b| b.label() == "Before saves from another PC"));
    // … and back again.
    desk.save("slot.sav", "four");
    lap.get(&desk, false).unwrap();
    assert_eq!(lap.all()["slot.sav"], "four");
}

#[test]
fn a_new_start_there_doesnt_go_over_the_saves_here() {
    let (desk, lap) = (pc("4"), pc("12"));
    desk.save("slot.sav", &"a hundred hours".repeat(100));
    lap.get(&desk, false).unwrap();
    lap.save("slot.sav", "new game");
    assert_eq!(desk.get(&lap, false).unwrap_err(), Stand::Ask(vec![Doubt::FarLess]));
    // Its saves gone: nothing to send, and here it is said.
    fs::remove_dir_all(lap.saves()).unwrap();
    assert_eq!(lap.make().unwrap_err(), No::Empty);
    assert_eq!(lap.get(&desk, false).unwrap_err(), Stand::Ask(vec![Doubt::GoneHere]));
}

#[test]
fn the_question_names_the_files_that_go() {
    let (desk, lap) = (pc("4"), pc("12"));
    desk.save("slot.sav", "here");
    desk.save("mine.sav", "only here");
    desk.save("video.cfg", "settings");
    lap.save("slot.sav", "there");
    let came = desk.came(&lap.make().unwrap());
    let c = desk.compare(&came).unwrap();
    assert_eq!((c.stand.clone(), c.go.clone()), (Stand::Ask(vec![Doubt::NeverInStep]), vec!["mine.sav".to_string()]));
    assert_eq!((c.here.files, c.here.bytes, c.there.files, c.there.bytes), (2, 13, 1, 5));
    assert!(c.here.newest.is_some() && c.there.newest.is_some());
    // Not without the player's word.
    let ok = || -> Ready { Arc::new(|| Ok(())) };
    assert_eq!(desk.take(&came, &c.shown, false, ok()).unwrap_err(), Cant::Changed);
    // Nor when it isn't any more what was shown.
    desk.save("mine.sav", "played on");
    assert_eq!(desk.take(&came, &c.shown, true, ok()).unwrap_err(), Cant::Changed);
    let c = desk.compare(&came).unwrap();
    let t = desk.take(&came, &c.shown, true, ok()).unwrap();
    assert_eq!(desk.all(), saves(&[("slot.sav", "there"), ("video.cfg", "settings")]));
    let undo = archive::read_index(&t.restored.undo.unwrap()).unwrap();
    assert_eq!((undo.files.len(), undo.other_pc.map(|o| o.asked)), (3, Some(true)));
}

#[test]
fn nothing_changes_when_the_other_pc_isnt_ready_or_the_saves_changed() {
    let (desk, lap) = (pc("4"), pc("12"));
    desk.save("slot.sav", "one");
    lap.get(&desk, false).unwrap();
    lap.save("slot.sav", "two");
    let came = desk.came(&lap.make().unwrap());
    let c = desk.compare(&came).unwrap();
    assert_eq!(c.stand, Stand::Newer);
    let gone = desk.take(&came, &c.shown, false, Arc::new(|| Err("Laptop is gone.".into())));
    assert!(matches!(gone, Err(Cant::Failed(e)) if e.contains("Laptop is gone")));
    assert_eq!(desk.all(), saves(&[("slot.sav", "one")]));
    assert!(desk.undos().is_empty(), "no copy kept of what is still there");
    // The game wrote here while the other PC was asked.
    let at = desk.saves().join("new.sav");
    let ready: Ready = Arc::new(move || {
        put(&at, "played");
        Ok(())
    });
    desk.take(&came, &c.shown, false, ready).unwrap();
    assert_eq!(desk.all(), saves(&[("new.sav", "played"), ("slot.sav", "two")]), "it isn't lost");
    // The other PC, asked whether it is as sent.
    let made = lap.make().unwrap();
    let still = |d: &str| lap.ask(|reply| What::Still { digest: d.into(), reply });
    assert_eq!(still(&made.state.digest), Ok(()));
    lap.save("slot.sav", "three");
    assert_eq!(still(&made.state.digest), Err(No::JustChanged));
}

/// Which saves are here is told without sending them; a file that looks as it did isn't read again.
#[test]
fn which_saves_are_here_is_told_without_them() {
    let desk = pc("4");
    let state = |seen: Option<Seen>| desk.ask(|reply| What::State { seen, reply });
    assert_eq!(state(None), Err(No::Empty));
    desk.save("slot.sav", "one");
    desk.save("video.cfg", "desk's screen");
    let (one, seen) = state(None).unwrap().unwrap();
    assert_eq!(one, desk.make().unwrap().state);
    assert_eq!(state(Some(seen.clone())), Ok(None), "as they were");
    assert_eq!(state(None).unwrap().unwrap().0, one);
    // As long as before, and with the same time.
    let slot = desk.saves().join("slot.sav");
    let time = fs::metadata(&slot).unwrap().modified().unwrap();
    fs::write(&slot, "two").unwrap();
    fs::File::options().write(true).open(&slot).unwrap().set_modified(time).unwrap();
    let two = state(None).unwrap().unwrap().0;
    assert!(two.digest != one.digest && two == desk.make().unwrap().state);
    // Its settings are nobody else's.
    desk.save("video.cfg", "another screen");
    assert_eq!(state(None).unwrap().unwrap().0.digest, two.digest);
    fs::write(&slot, "three").unwrap();
    assert_eq!(state(None), Err(No::JustChanged));
    desk.running.lock().insert(desk.game.id);
    assert_eq!(state(None), Err(No::Running));
}

#[test]
fn never_while_the_game_runs_or_just_after_it_saved() {
    let (desk, lap) = (pc("4"), pc("12"));
    desk.save("slot.sav", "one");
    let came = lap.came(&desk.make().unwrap());
    desk.running.lock().insert(7);
    lap.running.lock().insert(7);
    assert_eq!(desk.make().unwrap_err(), No::Running);
    assert_eq!(lap.compare(&came).unwrap_err(), Cant::Here(No::Running));
    desk.running.lock().clear();
    // Started between the question and the answer.
    lap.running.lock().clear();
    let c = lap.compare(&came).unwrap();
    lap.running.lock().insert(7);
    assert_eq!(lap.take(&came, &c.shown, true, Arc::new(|| Ok(()))).unwrap_err(), Cant::Here(No::Running));
    assert!(lap.all().is_empty());
    fs::write(desk.saves().join("slot.sav"), "just now").unwrap();
    assert_eq!(desk.make().unwrap_err(), No::JustChanged);
}

#[test]
fn what_isnt_sent() {
    let desk = pc("4");
    assert_eq!(desk.make().unwrap_err(), No::Empty);
    desk.save("video.cfg", "settings");
    assert_eq!(desk.make().unwrap_err(), No::Empty, "only settings");
    desk.save("slot.sav", "one");
    let made = desk.make().unwrap();
    assert_eq!(made.held, [(0, "video.cfg".to_string())]);
    // Nor what may hold a login; that PC hears it isn't missing.
    desk.save("session_token.dat", "secret");
    desk.save("Cookies", "secret");
    desk.save("account_save1.sav", "a save");
    let with = desk.make().unwrap();
    let names: Vec<String> = archive::read_index(&with.zip).unwrap().files.into_iter().map(|f| f.rel).collect();
    assert_eq!(names, ["account_save1.sav", "slot.sav"]);
    assert_eq!(with.held.len(), 3);
    for n in ["session_token.dat", "Cookies", "account_save1.sav"] {
        fs::remove_file(desk.saves().join(n)).unwrap();
    }
    // No path of this PC's goes with it.
    let index = archive::read_index(&made.zip).unwrap();
    assert_eq!(
        (index.roots[0].path.as_str(), index.roots[0].portable.as_str()),
        ("madeup", "<home>/.local/share/madeup")
    );
    assert!(!fs::read(&made.zip).unwrap().windows(5).any(|w| w == b"/home"));
    // What that PC has already isn't packed again.
    let dir = desk.ctx.paths.data_dir.join("sharing/to");
    let known = Some(made.state.digest);
    assert_eq!(desk.ask(|reply| What::Make { dir, known, reply }), Ok(None));
    desk.save("helper.dll", "x");
    assert_eq!(desk.make().unwrap_err(), No::Program);
    let online = Pc { game: GameInfo { online: true, ..desk.game.clone() }, ..desk };
    assert_eq!(online.make().unwrap_err(), No::Online);
}

/// A folder the player added goes only once it is known to hold saves, or they said so.
#[test]
fn a_folder_that_isnt_known_to_hold_saves_isnt_sent() {
    let mut desk = pc("4");
    let own = desk.home.join("Games/other");
    put(&own.join("data.bin"), "?");
    desk.game.names = vec!["Not in the list".into()];
    desk.game.game.name = "Not in the list".into();
    desk.game.own = vec![own.clone()];
    desk.game.check = Some(Default::default());
    assert_eq!(desk.make().unwrap_err(), No::NotSure);
    desk.game.check = Some(find::doubt::Check { fine: vec![own], ..Default::default() });
    assert_eq!(desk.make().unwrap().state.files, 1);
}

/// `index` in a zip as another PC might send it, with `files` as they are.
fn zip_of(to: &Path, index: &Index, files: &[(&str, &str)]) {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(fs::File::create(to).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    for (name, text) in files {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.start_file("lodestar-backup.json", opts).unwrap();
    zip.write_all(&serde_json::to_vec(index).unwrap()).unwrap();
    zip.finish().unwrap();
}

#[test]
fn a_bad_pc_can_only_write_the_games_saves() {
    let desk = pc("4");
    desk.save("slot.sav", "mine");
    put(&desk.home.join(".bashrc"), "mine");
    let good = {
        let lap = pc("12");
        lap.save("slot.sav", "theirs");
        archive::read_index(&lap.make().unwrap().zip).unwrap()
    };
    let try_it = |change: &dyn Fn(&mut Index), text: &str| {
        let mut index = good.clone();
        index.files[0].sha256 = archive::hex(&<sha2::Sha256 as sha2::Digest>::digest(text));
        index.files[0].size = text.len() as u64;
        change(&mut index);
        let zip = desk.ctx.paths.data_dir.join("x.zip");
        fs::create_dir_all(zip.parent().unwrap()).unwrap();
        let name = index.files.first().map_or_else(|| "none".into(), archive::entry_name);
        zip_of(&zip, &index, &[(&name, text)]);
        let came = Came { zip, state: State::default(), held: vec![], note: None };
        let c = desk.compare(&came).map(|c| c.stand);
        // (Whatever was said: the player clicks on "Use theirs".)
        let shown = received::state_of(
            &received::gather(&desk.game, &desk.ctx.env(), Some(&list()), &[], now()).unwrap().here().unwrap(),
        );
        let took = desk.take(&came, &shown.digest, true, Arc::new(|| Ok(())));
        (c, took)
    };
    let refused = |change: &dyn Fn(&mut Index), text: &str, what: &str| {
        let (c, took) = try_it(change, text);
        assert!(c.is_err() && took.is_err(), "{what}: {c:?}");
        assert_eq!(desk.all(), saves(&[("slot.sav", "mine")]), "{what}");
        assert_eq!(fs::read_to_string(desk.home.join(".bashrc")).unwrap(), "mine", "{what}");
    };
    let at = |portable: &'static str| move |i: &mut Index| i.roots[0].portable = portable.into();
    refused(&at("<home>"), "x", "the home folder");
    refused(&at("<home>/.config/autostart"), "x", "another folder in it");
    refused(&at("<home>/.local/share"), "x", "the folder above");
    refused(&at("<home>/../x"), "x", "up");
    refused(&at("/etc"), "x", "the system's");
    refused(&at("<base>/bin"), "x", "a folder of the game");
    refused(&|i| i.files[0].rel = "../../../../.bashrc".into(), "x", "up by the file's name");
    refused(&|i| i.files[0].rel = "/etc/x".into(), "x", "an absolute name");
    refused(&|i| i.files[0].rel = ".lodestar-restore-1/x".into(), "x", "a name of Lodestar's own");
    refused(&|i| i.files[0].rel = "start.sh".into(), "x", "a program by its name");
    refused(&|_| {}, "#!/bin/sh\nrm", "a program by what is in it");
    refused(&|i| i.files[0].size = 3, "xxxx", "another size");
    refused(&|i| i.files[0].sha256 = "0".repeat(64), "x", "another content");
    refused(&|i| i.console = "gba".into(), "x", "a console's");
    refused(&|i| i.format = 99, "x", "a newer format");
    refused(&|i| i.files.clear(), "x", "nothing in it");
    refused(&|i| i.files.push(i.files[0].clone()), "x", "a file twice");
    refused(&|i| i.files = vec![i.files[0].clone(); 60_000], "x", "too many files");
    refused(
        &|i| i.files.push(archive::FileRec { rel: "big".into(), size: u64::MAX - 1, ..i.files[0].clone() }),
        "x",
        "too large",
    );
    // The good one, marked as a program, and saying it is a copy kept by this PC itself.
    let (c, took) = try_it(
        &|i| {
            i.files[0].mode = 0o4777;
            i.kind = Kind::BeforeRestore;
            i.other_pc =
                Some(archive::OtherPc { asked: true, came: vec![desk.home.join(".bashrc").display().to_string()] });
        },
        "theirs",
    );
    assert_eq!(c, Ok(Stand::Ask(vec![Doubt::NeverInStep])));
    took.unwrap();
    assert_eq!(desk.all(), saves(&[("slot.sav", "theirs")]));
    let mode = fs::metadata(desk.saves().join("slot.sav")).unwrap().permissions().mode();
    assert_eq!(mode & 0o7111, 0, "{mode:o}");
    assert!(desk.home.join(".bashrc").exists());
}

/// A Windows game: its prefix is elsewhere on each PC, and has to be there.
#[test]
fn a_windows_games_saves_find_the_other_prefix() {
    let windows = |id: &str, prefix: &str| {
        let mut p = pc(id);
        p.game.windows = Some(true);
        p.game.launch_prefix = Some(p.home.join(prefix));
        p
    };
    let (desk, lap) = (windows("4", "Games/Heroic/Prefixes/Quest"), windows("12", "pfx/quest"));
    let user = |p: &Pc| p.game.launch_prefix.clone().unwrap().join("drive_c/users/steamuser/AppData/Local/MadeUp");
    put(&user(&desk).join("Slot.sav"), "one");
    let came = lap.came(&desk.make().unwrap());
    assert_eq!(lap.compare(&came).unwrap_err(), Cant::StartFirst);
    fs::create_dir_all(user(&lap).parent().unwrap()).unwrap();
    let c = lap.compare(&came).unwrap();
    assert_eq!(c.stand, Stand::Newer);
    lap.take(&came, &c.shown, false, Arc::new(|| Ok(()))).unwrap();
    assert_eq!(fs::read_to_string(user(&lap).join("Slot.sav")).unwrap(), "one");
    // The same file in other capitals is the same one.
    fs::rename(user(&lap).join("Slot.sav"), user(&lap).join("SLOT.SAV")).unwrap();
    let c = lap.compare(&came).unwrap();
    assert_eq!((c.stand, c.go), (Stand::Equal, vec![]));
    // The game set up anew there is told apart.
    let before = lap.make().unwrap().state;
    let prefix = lap.game.launch_prefix.clone().unwrap();
    fs::rename(&prefix, lap.home.join("old")).unwrap();
    put(&user(&lap).join("SLOT.SAV"), "one");
    let after = lap.make().unwrap().state;
    assert_eq!(before.digest, after.digest);
    assert_ne!(before.place, after.place);
}

/// The backup of what was there before puts all of it back, also the names.
#[test]
fn going_back_by_hand_leaves_no_mix() {
    let (desk, lap) = (pc("4"), pc("12"));
    desk.save("auto_40.sav", "forty");
    lap.save("auto_57.sav", "fifty-seven");
    let t = desk.get(&lap, true).unwrap();
    assert_eq!(desk.all(), saves(&[("auto_57.sav", "fifty-seven")]));
    let job = Job::Restore { game: desk.game.clone(), backup: t.restored.undo.unwrap(), agreed: vec![] };
    let mut l = Some((desk.ctx.paths.cache_dir.clone(), list()));
    do_job(&desk.ctx, job, &mut l, &desk.running, &|_| {}, &|| false);
    assert_eq!(desk.all(), saves(&[("auto_40.sav", "forty")]));
    // The laptop hears that it was by hand.
    assert_eq!(lap.get(&desk, false).unwrap_err(), Stand::Ask(vec![Doubt::PutBack, Doubt::MostGo]));
}

/// A folder that only the other PC had saves in isn't in the backup from before: what came to it stays, and is told.
#[test]
fn what_stays_from_the_other_pc_is_told() {
    let (desk, lap) = (pc("4"), pc("12"));
    desk.save("slot.sav", "mine");
    lap.save("slot.sav", "one");
    put(&lap.home.join(".local/share/madeup-more/extra.sav"), "extra");
    let t = desk.get(&lap, true).unwrap();
    let extra = desk.home.join(".local/share/madeup-more/extra.sav");
    assert!(extra.exists());
    let job = Job::Restore { game: desk.game.clone(), backup: t.restored.undo.unwrap(), agreed: vec![] };
    let mut l = Some((desk.ctx.paths.cache_dir.clone(), list()));
    let told = RefCell::new(None);
    let done = |d: Done| {
        if let Done::Restored { result, .. } = d {
            *told.borrow_mut() = Some(result.unwrap().from_other_pc);
        }
    };
    do_job(&desk.ctx, job, &mut l, &desk.running, &done, &|| false);
    assert_eq!(desk.all(), saves(&[("slot.sav", "mine")]));
    assert_eq!((told.into_inner(), extra.exists()), (Some(1), true));
}

/// A hundred rounds of playing here and there, getting saves, answers, cut-offs and news that doesn't arrive: what
/// was there is there still or in a backup, and nothing goes over saves it didn't come from unasked.
#[test]
fn whatever_happens_no_save_is_lost() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut any = |of: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % of
    };
    let pcs = [pc("4"), pc("12")];
    let (mut took, mut asked_often, mut cut) = (0, 0, 0);
    for round in 0..100 {
        let n = any(2) as usize;
        let (me, other) = (&pcs[n], &pcs[1 - n]);
        let before = me.all();
        if any(2) == 0 {
            // Each save tells all it came from.
            let so_far = before.get("slot.sav").cloned().unwrap_or_default();
            me.save("slot.sav", &format!("{so_far}{round},"));
            me.save(&format!("auto_{}.sav", any(4)), &format!("{round}"));
            continue;
        }
        let Ok(made) = other.make() else { continue };
        let came = me.came(&made);
        let c = me.compare(&came).unwrap();
        let asked = match &c.stand {
            Stand::NothingNewer(_) => continue,
            Stand::Ask(_) if any(3) == 0 => {
                let note = Note::next(me.note.borrow().as_ref(), c.mine, c.theirs, 3, round);
                *me.note.borrow_mut() = Some(Note { apart: true, ..note });
                continue;
            }
            Stand::Ask(_) => true,
            Stand::Equal | Stand::Newer => false,
        };
        let gone = any(4) == 0 && c.stand != Stand::Equal;
        let ready: Ready = Arc::new(move || if gone { Err("gone".into()) } else { Ok(()) });
        let taken = me.take(&came, &c.shown, asked, ready);
        let after = me.all();
        if gone {
            assert!(taken.is_err());
            assert_eq!(after, before, "round {round}");
            cut += 1;
            continue;
        }
        let taken = taken.unwrap();
        let slot = |s: &BTreeMap<String, String>| s.get("slot.sav").cloned().unwrap_or_default();
        assert!(asked || slot(&after).starts_with(&slot(&before)), "round {round}: {before:?} {after:?}");
        assert_eq!(slot(&after), slot(&other.all()), "round {round}");
        let kept: BTreeSet<(String, String)> = me
            .undos()
            .iter()
            .flat_map(|b| archive::verify(&b.path).unwrap().files)
            .map(|f| (f.rel, f.sha256))
            .collect();
        for (name, text) in &before {
            let sha = archive::hex(&<sha2::Sha256 as sha2::Digest>::digest(text));
            let there = after.get(name) == Some(text) || kept.contains(&(name.clone(), sha));
            assert!(there, "round {round}: {name} of {before:?} is lost");
        }
        (took, asked_often) = (took + 1, asked_often + i32::from(asked));
        let note = Note::next(me.note.borrow().as_ref(), taken.mine, taken.theirs, 3, round);
        *me.note.borrow_mut() = Some(note);
        // (The news that they arrived may be lost.)
        if any(4) > 0 {
            let note = Note::next(other.note.borrow().as_ref(), made.mine, taken.state, 3, round);
            *other.note.borrow_mut() = Some(note);
        }
    }
    assert!(took > 10 && asked_often > 3 && cut > 3, "{took} taken, {asked_often} asked, {cut} cut off");
}

/// An older save put back by the player isn't news to go over the other PC's, also when nothing was there to copy.
#[test]
fn a_backup_put_back_there_is_asked_about() {
    let (desk, lap) = (pc("4"), pc("12"));
    lap.save("slot.sav", "last week");
    let job = |j: Job| {
        let mut list = Some((lap.ctx.paths.cache_dir.clone(), list()));
        do_job(&lap.ctx, j, &mut list, &lap.running, &|_| {}, &|| false);
    };
    job(Job::Backup { games: vec![lap.game.clone()], kind: Kind::Manual, by_hand: true });
    let old = lap.undos().remove(0).path;
    lap.save("slot.sav", "this week");
    desk.get(&lap, false).unwrap();
    fs::remove_dir_all(lap.saves()).unwrap();
    job(Job::Restore { game: lap.game.clone(), backup: old, agreed: vec![] });
    put(&lap.saves().join("slot.sav"), "last week");
    assert_eq!(desk.get(&lap, false).unwrap_err(), Stand::Ask(vec![Doubt::PutBack]));
    desk.get(&lap, true).unwrap();
    // Settled: what is played on from there is newer again.
    lap.save("slot.sav", "last week, and on");
    desk.get(&lap, false).unwrap();
}

/// The same when the player restores a backup by hand.
#[test]
fn a_backup_drive_that_goes_stops_a_restore_by_hand() {
    let mut desk = pc("4");
    desk.ctx.chosen = true;
    crate::saves::away::make(&desk.ctx.paths.data_dir, &desk.ctx.folder).unwrap();
    let job = |j: Job| {
        let mut list = Some((desk.ctx.paths.cache_dir.clone(), list()));
        let said = RefCell::new(None);
        let done = |d: Done| {
            if let Done::Restored { result, .. } = d {
                *said.borrow_mut() = Some(result);
            }
        };
        do_job(&desk.ctx, j, &mut list, &desk.running, &done, &|| false);
        said.into_inner()
    };
    desk.save("slot.sav", "old");
    job(Job::Backup { games: vec![desk.game.clone()], kind: Kind::Manual, by_hand: true });
    let backup = desk.undos().remove(0).path;
    desk.save("slot.sav", "new");
    let (mount, drive) = (desk.ctx.folder.clone(), desk.ctx.folder.with_file_name("drive"));
    let (from, to) = (mount.clone(), drive.clone());
    BEFORE_WRITING.set(Some(Box::new(move || {
        fs::rename(&from, &to).unwrap();
        fs::create_dir(&from).unwrap();
    })));
    let said = job(Job::Restore { game: desk.game.clone(), backup: backup.clone(), agreed: vec![] });
    BEFORE_WRITING.set(None);
    assert!(said.unwrap().unwrap_err().contains("isn't there"));
    assert_eq!(desk.all(), saves(&[("slot.sav", "new")]));
    assert!(fs::read_dir(&mount).unwrap().next().is_none(), "nothing is made there");
    fs::remove_dir(&mount).unwrap();
    fs::rename(&drive, &mount).unwrap();
    job(Job::Restore { game: desk.game.clone(), backup, agreed: vec![] }).unwrap().unwrap();
    assert_eq!(desk.all(), saves(&[("slot.sav", "old")]));
}

/// The laptop took newer saves from here, and word of it got lost. Then an older backup is put back here: the
/// laptop's aren't newer than that, though the note has just these.
#[test]
fn a_backup_put_back_here_is_asked_about() {
    let (desk, lap) = (pc("4"), pc("12"));
    let job = |j: Job| {
        let mut list = Some((desk.ctx.paths.cache_dir.clone(), list()));
        do_job(&desk.ctx, j, &mut list, &desk.running, &|_| {}, &|| false);
    };
    desk.save("slot.sav", "one");
    lap.get(&desk, false).unwrap();
    job(Job::Backup { games: vec![desk.game.clone()], kind: Kind::Manual, by_hand: true });
    let old = desk.undos().remove(0).path;
    let noted = desk.note.borrow().clone();
    desk.save("slot.sav", "two");
    lap.get(&desk, false).unwrap();
    *desk.note.borrow_mut() = noted;
    job(Job::Restore { game: desk.game.clone(), backup: old, agreed: vec![] });
    put(&desk.saves().join("slot.sav"), "one");
    assert_eq!(desk.get(&lap, false).unwrap_err(), Stand::Ask(vec![Doubt::PutBackHere]));
    assert_eq!(desk.all(), saves(&[("slot.sav", "one")]));
}

/// A file here that isn't sent (settings), which the other PC takes for a save.
#[test]
fn a_file_that_isnt_a_save_here_is_asked_about() {
    let (desk, lap) = (pc("4"), pc("12"));
    lap.save("slot.sav", "one");
    let index = archive::read_index(&lap.make().unwrap().zip).unwrap();
    desk.save("video.cfg", "mine");
    let mut index = index;
    index.files[0].rel = "video.cfg".into();
    let zip = desk.ctx.paths.data_dir.join("x.zip");
    fs::create_dir_all(zip.parent().unwrap()).unwrap();
    zip_of(&zip, &index, &[(&archive::entry_name(&index.files[0]), "one")]);
    let came = Came { zip, state: State::default(), held: vec![], note: None };
    assert_eq!(desk.compare(&came).unwrap().stand, Stand::Ask(vec![Doubt::OnlyHere]));
    // The very same: nothing would be lost.
    desk.save("video.cfg", "one");
    assert_eq!(desk.compare(&came).unwrap().stand, Stand::Newer);
}

/// The list of what was put back by hand can't be read: asked, not taken for "nothing was".
#[test]
fn a_broken_list_of_backups_put_back_is_asked_about() {
    let (desk, lap) = (pc("4"), pc("12"));
    lap.save("slot.sav", "one");
    desk.get(&lap, false).unwrap();
    put(&lap.ctx.journal_dir().join(BY_HAND), "{");
    lap.save("slot.sav", "two");
    assert_eq!(desk.get(&lap, false).unwrap_err(), Stand::Ask(vec![Doubt::PutBack]));
    desk.get(&lap, true).unwrap();
    lap.save("slot.sav", "three");
    desk.get(&lap, false).unwrap();
}

/// The drive with the backup folder goes right before the undo backup is written: nothing is replaced, and no
/// backup lands in the empty folder that may stay where the drive was.
#[test]
fn a_backup_drive_that_goes_changes_nothing() {
    for stays in [true, false] {
        let (mut desk, lap) = (pc("4"), pc("12"));
        desk.ctx.chosen = true;
        crate::saves::away::make(&desk.ctx.paths.data_dir, &desk.ctx.folder).unwrap();
        desk.save("slot.sav", "mine");
        lap.save("slot.sav", "one");
        desk.get(&lap, true).unwrap();
        lap.save("slot.sav", "two");
        let came = desk.came(&lap.make().unwrap());
        let shown = desk.compare(&came).unwrap().shown;
        let (mount, drive) = (desk.ctx.folder.clone(), desk.ctx.folder.with_file_name("drive"));
        let (from, to) = (mount.clone(), drive.clone());
        BEFORE_WRITING.set(Some(Box::new(move || {
            fs::rename(&from, &to).unwrap();
            if stays {
                fs::create_dir(&from).unwrap();
            }
        })));
        let got = desk.take(&came, &shown, true, Arc::new(|| Ok(())));
        BEFORE_WRITING.set(None);
        assert!(matches!(&got, Err(Cant::Failed(why)) if why.contains("isn't there")), "stays: {stays}");
        assert_eq!(desk.all(), saves(&[("slot.sav", "one")]));
        assert_eq!(mount.exists(), stays);
        assert!(!stays || fs::read_dir(&mount).unwrap().next().is_none(), "nothing is made there");
        // Back again: they come, with a backup.
        if stays {
            fs::remove_dir(&mount).unwrap();
        }
        fs::rename(&drive, &mount).unwrap();
        let t = desk.take(&came, &shown, true, Arc::new(|| Ok(()))).unwrap();
        assert!(t.restored.undo.is_some_and(|u| u.starts_with(&mount)));
        assert_eq!(desk.all(), saves(&[("slot.sav", "two")]));
    }
}

/// One copy after every play on the other PC: over their limit only the last ones stay, also for this very game, and
/// all of them while an interrupted restore waits to be finished.
#[test]
fn the_copies_made_on_the_way_dont_pile_up() {
    let (desk, lap) = (pc("4"), pc("12"));
    let play = |n: usize| {
        desk.save("slot.sav", &format!("save {n}"));
        lap.get(&desk, false).unwrap();
        lap.undos().len()
    };
    assert_eq!((0..8).map(play).max(), Some(7), "no such limit");
    lap.ctx.limits.lock().from_pcs = Some(1);
    let journal = lap.ctx.journal_dir().join("restore-journal.json");
    put(&journal, "cut off");
    assert_eq!(lap.ctx.tidy(None, &[]), Tidy::default());
    fs::remove_file(&journal).unwrap();
    lap.ctx.limits.lock().busy = [lap.game.game.key()].into();
    assert_eq!(lap.ctx.tidy(None, &[]), Tidy::default(), "its saves are on their way");
    let left = play(8);
    // (One more when a week ended just now.)
    assert!((5..=6).contains(&left), "{left}");
    assert_eq!(lap.all()["slot.sav"], "save 8");
}

/// The clock was set back: the copy made now still is the game's newest.
#[test]
fn a_copy_made_with_the_clock_set_back_comes_after_the_newest() {
    let (desk, lap) = (pc("4"), pc("12"));
    desk.save("slot.sav", "one");
    lap.get(&desk, false).unwrap();
    let ahead = now() + 90 * 86_400;
    let root = RootIn { path: lap.saves(), portable: String::new(), files: vec!["slot.sav".into()] };
    let plan = archive::Plan {
        game: lap.game.game.clone(),
        kind: Kind::Manual,
        created: ahead,
        roots: vec![root],
        skipped: vec![],
    };
    archive::write(&store::new_path(&store::game_dir(&lap.ctx.folder, &lap.game.game), ahead), &plan).unwrap();
    desk.save("slot.sav", "two");
    let undo = lap.get(&desk, false).unwrap().restored.undo.unwrap();
    assert_eq!(archive::read_index(&undo).unwrap().created, ahead + 1);
}
