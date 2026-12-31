//! Emulated games' saves backed up and restored by whole jobs, in a made-up home with RetroArch.

use super::*;
use crate::emulation::detect::InstallKind;
use crate::saves::emu::tests::{
    Home, home, madeup_home, ryujinx_added, ryujinx_forgets, ryujinx_now, ryujinx_played, told_home, write,
};
use std::fs;

fn quest() -> Home {
    let mut h = home("nintendo_gameboyadvance", "gba/Quest.gba", &["mgba", "vbam"]);
    // (Which core is preferred isn't this file's concern.)
    h.game.edits.emulator = Some("retroarch".into());
    h.game.edits.emulator_profile = Some("mgba".into());
    h.game.source_id = "quest".into();
    h.save("mGBA/Quest.srm");
    h.save("mGBA/Other.srm");
    h
}

/// The program, once it is seen by its name.
fn started(program: &mut std::process::Command) -> std::process::Child {
    let name = Path::new(program.get_program()).file_name().unwrap().to_string_lossy().into_owned();
    let child = program.spawn().unwrap();
    super::tests::wait_for_name(&child, &name);
    child
}

fn job(h: &Home, job: Job) -> Vec<Done> {
    let ctx = Ctx {
        folder: h.home.join("backups"),
        chosen: false,
        limits: Default::default(),
        paths: crate::config::Paths {
            home: h.home.clone(),
            config_dir: h.home.join("lodestar/config"),
            data_dir: h.home.join("lodestar/data"),
            cache_dir: h.home.join("lodestar/cache"),
        },
        scan: Default::default(),
        online: false,
        cloud_backed: vec![],
        turn: None,
    };
    let got = std::cell::RefCell::new(vec![]);
    do_job(&ctx, job, &mut None, &Default::default(), &|d| got.borrow_mut().push(d), &|| false);
    got.into_inner()
}

fn back_up_now(h: &Home, kind: Kind) -> Outcome {
    let got = job(h, Job::Backup { games: vec![h.info()], kind, by_hand: true });
    got.into_iter()
        .find_map(|d| if let Done::BackedUp { mut results, .. } = d { results.pop().map(|r| r.2) } else { None })
        .expect("a result")
}

fn newest(h: &Home) -> store::Backup {
    store::list_game(&h.home.join("backups"), &h.info().game, &Default::default()).remove(0)
}

fn restore_now(h: &Home, backup: PathBuf) -> Result<restore::Restored, String> {
    let got = job(h, Job::Restore { game: h.info(), backup, agreed: vec![] });
    got.into_iter()
        .find_map(|d| if let Done::Restored { result, .. } = d { Some(result) } else { None })
        .expect("a result")
}

fn view(h: &Home) -> View {
    let got = job(h, Job::Look { game: h.info() });
    got.into_iter().find_map(|d| if let Done::Looked { view, .. } = d { Some(view) } else { None }).expect("a view")
}

fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

#[test]
fn a_save_comes_back_and_nothing_beside_it_is_touched() {
    let h = quest();
    let dir = h.ra.join("saves/mGBA");
    assert_eq!(view(&h).changed, None);
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let b = newest(&h);
    assert_eq!((b.files, b.console.as_str()), (1, "nintendo_gameboyadvance"));
    assert_eq!(archive::read_index(&b.path).unwrap().cores, ["mGBA"]);
    let v = view(&h);
    assert_eq!((v.changed, v.unplaced.clone(), v.known), (Some(false), None, true));
    assert_eq!(v.folders.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), [dir.join("Quest.srm")]);
    assert_eq!(back_up_now(&h, Kind::Timed), Outcome::Same);
    // Lost, and the emulator's folder with it (another computer).
    fs::write(dir.join("Other.srm"), b"played on").unwrap();
    fs::write(dir.join("Quest.srm"), b"worse").unwrap();
    assert_eq!(view(&h).changed, Some(true));
    restore_now(&h, b.path.clone()).unwrap();
    assert_eq!((read(&dir.join("Quest.srm")), read(&dir.join("Other.srm"))), ("save".into(), "played on".into()));
    fs::remove_dir_all(&dir).unwrap();
    restore_now(&h, b.path).unwrap();
    assert_eq!(read(&dir.join("Quest.srm")), "save");
    assert!(!dir.join("Other.srm").exists());
    assert_eq!(read(&h.home.join("roms/gba/Quest.gba")), "rom");
}

/// One of the game's files left out since: a restore puts back the others only.
#[test]
fn a_file_left_out_is_not_restored() {
    let h = quest();
    let dir = h.ra.join("saves/mGBA");
    let (save, clock) = (dir.join("Quest.srm"), write(&dir.join("Quest.rtc"), b"clock"));
    back_up_now(&h, Kind::Manual);
    let b = newest(&h);
    assert_eq!(b.files, 2);
    for f in [&save, &clock] {
        fs::write(f, b"since").unwrap();
    }
    let info = || find::GameInfo { off: vec![clock.clone()], ..h.info() };
    let got = job(&h, Job::Restore { game: info(), backup: b.path.clone(), agreed: vec![] });
    let ok = got.iter().any(|d| matches!(d, Done::Restored { result: Ok(r), .. } if r.left.len() == 1));
    assert!(ok, "{got:?}");
    assert_eq!((read(&save).as_str(), read(&clock).as_str()), ("save", "since"));
    // In a folder the player added, nothing is left out.
    let own = find::GameInfo { off: vec![clock.clone()], own: vec![dir.clone()], ..h.info() };
    job(&h, Job::Restore { game: own, backup: b.path, agreed: vec![] });
    assert_eq!(read(&clock), "clock");
}

#[test]
fn a_restore_goes_where_the_emulator_saves_now() {
    let mut h = quest();
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    fs::create_dir_all(h.home.join("Elsewhere")).unwrap();
    write(&h.ra.join("retroarch.cfg"), b"savefile_directory = \"~/Elsewhere\"\n");
    fs::write(h.ra.join("saves/mGBA/Quest.srm"), b"old place").unwrap();
    let r = restore_now(&h, b.clone()).unwrap();
    assert_eq!(r.moved.len(), 1);
    assert_eq!(read(&h.home.join("Elsewhere/mGBA/Quest.srm")), "save");
    assert_eq!(read(&h.ra.join("saves/mGBA/Quest.srm")), "old place");
    // Another core has a file of that name too, but may not read this one.
    h.game.edits.emulator_profile = Some("vbam".into());
    let theirs = write(&h.home.join("Elsewhere/VBA-M/Quest.srm"), b"theirs");
    let why = restore_now(&h, b.clone()).unwrap_err();
    assert!(why.contains("mGBA core") && why.contains("VBA-M"), "{why}");
    assert_eq!(read(&theirs), "theirs");
    h.game.edits.emulator_profile = Some("mgba".into());
    // Another game file: its saves have another name, so nothing is put anywhere.
    h.game.emu.as_mut().unwrap().rom = write(&h.home.join("roms/gba/Quest (Rev 1).gba"), b"rom");
    let why = restore_now(&h, b).unwrap_err();
    assert!(why.contains("can't tell where Quest's saves"), "{why}");
}

/// A zip changed by hand, or made when the folders were others: never over a ROM, a BIOS file, a
/// key or another game's save.
#[test]
fn a_backup_never_writes_over_what_isnt_the_games_save() {
    let mut h = quest();
    let roms = h.home.join("roms/gba");
    write(&roms.join("prod.keys"), b"key");
    write(&roms.join("scph5501.bin"), b"bios");
    h.own = vec![roms.clone()];
    for (root, file) in [
        (&roms, "Quest.gba"),
        (&roms, "prod.keys"),
        (&roms, "scph5501.bin"),
        (&h.ra.join("saves/mGBA"), "Other.srm"),
        (&h.ra, "retroarch.cfg"),
    ] {
        let at = write(&root.join(file), b"from the backup");
        let info = h.info();
        let plan = archive::Plan {
            game: info.game.clone(),
            kind: Kind::Manual,
            created: 1_000,
            roots: vec![archive::RootIn { path: root.clone(), portable: String::new(), files: vec![file.into()] }],
            skipped: vec![],
        };
        let path = store::new_path(&store::game_dir(&h.home.join("backups"), &info.game), 1_000);
        archive::write(&path, &plan).unwrap();
        fs::write(&at, b"as it was").unwrap();
        assert!(restore_now(&h, path).is_err(), "{file}");
        assert_eq!(read(&at), "as it was", "{file}");
    }
}

/// Some cores write the whole changed disk as the save: it holds the game, and is still its save.
#[test]
fn a_save_that_is_the_whole_game_is_backed_up_and_comes_back_whole() {
    // Both sides of a disk, as FCEUmm writes them, without the header the game file may have.
    let mut disk = vec![0u8; 2 * 65_500];
    disk[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
    disk[65_500..][..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
    let mut played = disk.clone();
    played[70_000..70_004].copy_from_slice(b"save");
    // A 64DD disk after the cartridge's saves, as ParaLLEl N64 writes them.
    let mut with_64dd = vec![0u8; 70_924_480];
    with_64dd[70_000_000..70_000_004].copy_from_slice(b"save");
    for (console, rom, core, name, save) in [
        ("nintendo_famicom_disk", "fds/Quest.fds", "fceumm", "FCEUmm", &played),
        // A zipped disk in the folder of the NES games.
        ("nintendo_nes", "nes/Quest.zip", "fceumm", "FCEUmm", &played),
        ("nintendo_64", "n64/Quest.ndd", "parallel_n64", "ParaLLEl N64", &with_64dd),
    ] {
        let mut h = home(console, rom, &[core]);
        h.game.source_id = "quest".into();
        let game = write(&h.home.join("roms").join(rom), &disk);
        let at = write(&h.ra.join("saves").join(name).join("Quest.srm"), save);
        assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)), "{rom}");
        let b = newest(&h);
        assert_eq!((b.files, view(&h).refused), (1, 0), "{rom}: the save, not the game file");
        // Over another state of it, and when it is gone.
        write(&at, &disk);
        restore_now(&h, b.path.clone()).unwrap();
        assert!(fs::read(&at).unwrap() == *save, "{rom}");
        fs::remove_file(&at).unwrap();
        restore_now(&h, b.path).unwrap();
        assert!(fs::read(&at).unwrap() == *save, "{rom}");
        assert!(fs::read(&game).unwrap() == disk, "{rom}: the game file is as it was");
    }
}

/// A Game Boy and a NES game of one name, and RetroArch's whole save folder added for one.
#[test]
fn a_namesakes_save_isnt_in_the_backup_nor_written_by_a_restore() {
    let mut h = home("nintendo_gameboy", "gb/Quest.gb", &["gambatte"]);
    h.game.source_id = "quest".into();
    h.game.edits.emulator_args = "--appendconfig=/x.cfg".into();
    h.own = vec![h.ra.join("saves")];
    h.save("Gambatte/Quest.srm");
    h.save("FCEUmm/Quest.srm");
    back_up_now(&h, Kind::Manual);
    let b = newest(&h);
    assert_eq!(b.files, 1);
    let (mine, theirs) = (h.own[0].join("Gambatte/Quest.srm"), h.own[0].join("FCEUmm/Quest.srm"));
    fs::write(&mine, b"worse").unwrap();
    fs::write(&theirs, b"played on").unwrap();
    restore_now(&h, b.path).unwrap();
    assert_eq!((read(&mine), read(&theirs)), ("save".into(), "played on".into()));
    // Nor by a backup that has it.
    let info = h.info();
    let plan = archive::Plan {
        game: info.game.clone(),
        kind: Kind::Manual,
        created: 1_000,
        roots: vec![archive::RootIn {
            path: h.own[0].clone(),
            portable: String::new(),
            files: vec!["Gambatte/Quest.srm".into(), "FCEUmm/Quest.srm".into()],
        }],
        skipped: vec![],
    };
    let path = store::new_path(&store::game_dir(&h.home.join("backups"), &info.game), 1_000);
    archive::write(&path, &plan).unwrap();
    fs::write(&theirs, b"played further").unwrap();
    assert!(restore_now(&h, path).is_err());
    assert_eq!(read(&theirs), "played further");
}

#[test]
fn a_game_whose_place_isnt_known_says_why() {
    let h = home("atari_2600", "2600/Quest.a26", &["stella"]);
    let why = crate::saves::emu::Unplaced::Core("Stella".into());
    let Outcome::NoSaves { known: false, why: said } = back_up_now(&h, Kind::Manual) else { panic!("saves") };
    assert_eq!(said, crate::saves::report::Why::Unplaced(why.clone()));
    assert_eq!(view(&h).unplaced, Some(why));
}

/// Nothing is restored, and nothing backed up on schedule, while the emulator is open: it writes
/// the save it has in memory when it closes.
#[test]
fn everything_waits_while_the_emulator_is_open() {
    let h = quest();
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    fs::write(h.ra.join("saves/mGBA/Quest.srm"), b"new").unwrap();
    // A program of this test's own stands in for it.
    let exe = h.home.join("bin/retroarch");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::copy("/bin/sleep", &exe).unwrap();
    crate::test_support::chmod_exe(&exe);
    let mut open = started(std::process::Command::new(&exe).arg("60"));
    let refused = restore_now(&h, b.clone());
    let timed = job(&h, Job::Backup { games: vec![h.info()], kind: Kind::Timed, by_hand: false });
    // By hand it is copied as it is, and said that a newer save may still be in memory.
    let id = h.info().id;
    let by_hand = job(&h, Job::Backup { games: vec![h.info()], kind: Kind::Manual, by_hand: true });
    assert!(matches!(&by_hand[..], [Done::BackedUp { open, .. }] if *open == [id]), "{by_hand:?}");
    open.kill().unwrap();
    open.wait().unwrap();
    assert!(refused.unwrap_err().contains("Close it first"));
    assert!(matches!(&timed[..], [Done::BackedUp { results, .. }] if results.is_empty()), "still due: {timed:?}");
    assert_eq!(read(&h.ra.join("saves/mGBA/Quest.srm")), "new");
    let closed = job(&h, Job::Backup { games: vec![h.info()], kind: Kind::Manual, by_hand: true });
    assert!(matches!(&closed[..], [Done::BackedUp { open, .. }] if open.is_empty()), "{closed:?}");
    restore_now(&h, b).unwrap();
    assert_eq!(read(&h.ra.join("saves/mGBA/Quest.srm")), "save");
}

/// RetroArch run by another file than the one Lodestar knows (a wrapper, a start script), with this
/// home's settings: also seen.
#[test]
fn everything_waits_while_a_wrapped_retroarch_is_open() {
    let h = quest();
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    fs::write(h.ra.join("saves/mGBA/Quest.srm"), b"new").unwrap();
    let exe = h.home.join("store/retroarch");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::copy("/bin/sleep", &exe).unwrap();
    crate::test_support::chmod_exe(&exe);
    let mut open = started(std::process::Command::new(&exe).arg("60").env("HOME", &h.home));
    let refused = restore_now(&h, b);
    let timed = job(&h, Job::Backup { games: vec![h.info()], kind: Kind::Timed, by_hand: false });
    open.kill().unwrap();
    open.wait().unwrap();
    assert!(refused.unwrap_err().contains("Close it first"));
    assert!(matches!(&timed[..], [Done::BackedUp { results, .. }] if results.is_empty()), "{timed:?}");
}

/// A restore that was cut off is finished only once RetroArch is closed, whatever file started it: the restore wrote down
/// how it is called.
#[test]
fn an_interrupted_restore_waits_while_a_wrapped_retroarch_is_open() {
    let h = quest();
    back_up_now(&h, Kind::Manual);
    let (b, save) = (newest(&h).path, h.ra.join("saves/mGBA/Quest.srm"));
    fs::write(&save, b"new").unwrap();
    let journals = h.home.join("lodestar/data/save-backups");
    let journal = journals.join("restore-journal.json");
    // What a restore writes down.
    let (seen, at) = (std::rc::Rc::new(std::cell::RefCell::new(None)), journal.clone());
    let into = seen.clone();
    let read_it = move || {
        let j = fs::read(&at).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        into.replace_with(|had| j.map(|j| j["watch_names"].clone()).or(had.take()));
    };
    WHEN_LOOKED.set(Some(Box::new(read_it)));
    restore_now(&h, b.clone()).unwrap();
    WHEN_LOOKED.set(None);
    let names = seen.take().expect("the journal was there");
    assert_eq!(names, serde_json::json!(["retroarch"]));
    // One that is cut off.
    fs::write(&save, b"new").unwrap();
    restore::cut_off(&b, &h.home.join("backups"), &journals, &h.home);
    let mut j: serde_json::Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    j["watch_names"] = names;
    fs::write(&journal, serde_json::to_vec(&j).unwrap()).unwrap();
    let exe = h.home.join("store/retroarch");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::copy("/bin/sleep", &exe).unwrap();
    crate::test_support::chmod_exe(&exe);
    let mut open = started(std::process::Command::new(&exe).arg("60").env("HOME", &h.home));
    let recovered = || {
        let got = job(&h, Job::Look { game: h.info() });
        got.into_iter().find_map(|d| if let Done::Recovered(r) = d { Some(r) } else { None }).expect("a recovery")
    };
    let waits = recovered();
    let still = journal.exists();
    open.kill().unwrap();
    open.wait().unwrap();
    assert!(waits.held.is_some_and(|w| w.contains("retroarch")) && !waits.settled && still);
    assert!(recovered().settled && !journal.exists());
    assert_eq!(read(&save), "new");
}

/// The same files in the same folder, but another user's now: the older backup can't go back, so it isn't theirs.
#[test]
fn a_folder_that_is_another_users_now_is_backed_up_anew() {
    let (h, _) = ryujinx_played();
    let made = |kind: Kind| back_up_now(&h, kind);
    assert!(matches!(made(Kind::Manual), Outcome::Made(_)));
    assert!(matches!(made(Kind::Manual), Outcome::Same));
    let first = newest(&h).path;
    ryujinx_now(&h, true);
    assert_ne!(view(&h).changed, Some(false), "the page doesn't say that it is backed up");
    assert!(matches!(made(Kind::Timed), Outcome::Made(_)));
    assert!(matches!(made(Kind::Timed), Outcome::Same));
    assert!(matches!(made(Kind::Manual), Outcome::Same));
    let why = restore_now(&h, first).unwrap_err();
    assert!(why.contains("those of Eve (user 55667788)."), "{why}");
    assert!(restore_now(&h, newest(&h).path).unwrap().same);
}

/// A folder the player added is another user's now, or another game's: it says why nothing is put back, and what is
/// there now doesn't go into this game's backups when it is another game's.
#[test]
fn an_added_folder_that_is_anothers_now_is_said() {
    for eves in [true, false] {
        let h = ryujinx_added();
        assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
        let first = newest(&h).path;
        let save = h.own[0].join("progress.bin");
        fs::write(&save, b"theirs").unwrap();
        ryujinx_now(&h, eves);
        let why = restore_now(&h, first.clone()).unwrap_err();
        let whose = if eves { "Eve (user 55667788), game 0100ABCD00012000" } else { "game 0100ABCD00022000" };
        assert!(why.contains("uses for other saves now") && why.contains(whose), "{why}");
        assert_eq!(read(&save), "theirs");
        if !eves {
            // (Also after a backup from when Ryujinx's list was lost.)
            ryujinx_forgets(&h);
            assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
            ryujinx_now(&h, false);
        }
        let first = newest(&h).path;
        let again = back_up_now(&h, Kind::Manual);
        match &again {
            Outcome::Made(_) => assert!(eves),
            Outcome::Failed(why) => assert!(!eves && why.contains("another game"), "{why}"),
            _ => panic!("{again:?}"),
        }
        assert_eq!(newest(&h).path == first, !eves);
    }
}

/// Ryujinx under each of the names it has: nothing is put back while it is open, then only its `0`.
#[test]
fn a_restore_waits_while_ryujinx_is_open() {
    let (h, dir) = ryujinx_played();
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    let (save, copy, notes) = (dir.join("0/progress.bin"), dir.join("1/progress.bin"), dir.join("ExtraData0"));
    for f in [&save, &copy] {
        fs::write(f, b"new").unwrap();
    }
    for name in ["Ryujinx", ".Ryujinx-wrapped", "ryujinx", "Ryujinx.Ava"] {
        let exe = h.home.join("store").join(name);
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::copy("/bin/sleep", &exe).unwrap();
        crate::test_support::chmod_exe(&exe);
        let mut open = started(std::process::Command::new(&exe).arg("60").env("HOME", &h.home));
        let refused = restore_now(&h, b.clone());
        open.kill().unwrap();
        open.wait().unwrap();
        assert!(refused.unwrap_err().contains("Close it first"), "{name}");
        assert_eq!(read(&save), "new", "{name}");
    }
    let r = restore_now(&h, b).unwrap();
    assert!(r.undo.is_some(), "the save it replaced");
    assert_eq!([&save, &copy, &notes].map(|f| read(f)), ["save", "new", "notes"]);
}

/// Restoring follows the same rules as for other games: only the file it replaces is copied
/// first, what the backup doesn't have stays, and the page doesn't say "changed" of saves that are
/// in a backup.
#[test]
fn a_restore_copies_what_it_replaces_and_the_page_agrees() {
    let h = quest();
    let dir = h.ra.join("saves/mGBA");
    let quest = dir.join("Quest.srm");
    let made = ["first", "second"].map(|s| {
        fs::write(&quest, s).unwrap();
        assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)), "{s}");
        newest(&h).path
    });
    fs::write(&quest, "the third").unwrap();
    assert_eq!(view(&h).changed, Some(true));
    // An earlier one put back, then the saves from before that.
    let r = restore_now(&h, made[0].clone()).unwrap();
    assert_eq!((read(&quest).as_str(), view(&h).changed), ("first", Some(false)));
    let undo = r.undo.expect("the save it replaced");
    let kept = archive::read_index(&undo).unwrap();
    assert_eq!(kept.files.iter().map(|f| f.rel.clone()).collect::<Vec<_>>(), ["Quest.srm"]);
    restore_now(&h, undo).unwrap();
    assert_eq!((read(&quest).as_str(), view(&h).changed), ("the third", Some(false)));
    // The game made another file since: counted before, left there, and worth a backup.
    let clock = write(&dir.join("Quest.rtc"), b"clock");
    let soon = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    for p in [&clock, &dir.join("Other.srm")] {
        fs::File::options().write(true).open(p).unwrap().set_modified(soon).unwrap();
    }
    let count = job(&h, Job::Newer { game: h.info(), backup: made[1].clone() });
    assert!(matches!(count[..], [Done::Newer { found: Beside { count: 1, .. }, .. }]), "{count:?}");
    let r = restore_now(&h, made[1].clone()).unwrap();
    // (Other games save there too, so the files left aren't counted after it.)
    assert_eq!((read(&quest).as_str(), read(&clock).as_str(), r.left_alone), ("second", "clock", 0));
    assert_eq!(view(&h).changed, Some(true));
}

/// Two saves of one size written within a second are two saves.
#[test]
fn a_save_of_the_same_second_is_not_taken_for_an_earlier_one() {
    let h = quest();
    let quest = h.ra.join("saves/mGBA/Quest.srm");
    let at = |text: &str, nanos: u32| {
        fs::write(&quest, text).unwrap();
        let time = std::time::UNIX_EPOCH + std::time::Duration::new(1_700_000_000, nanos);
        fs::File::options().write(true).open(&quest).unwrap().set_modified(time).unwrap();
    };
    at("first", 1_000);
    back_up_now(&h, Kind::Manual);
    at("again", 2_000);
    assert_eq!(view(&h).changed, Some(true));
    at("first", 3_000);
    assert_eq!(view(&h).changed, Some(false), "written again, the same");
}

/// … and where RetroArch keeps them now, once its save folder was changed.
#[test]
fn the_page_agrees_after_the_save_folder_moved() {
    let h = quest();
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    fs::create_dir_all(h.home.join("Elsewhere")).unwrap();
    write(&h.ra.join("retroarch.cfg"), b"savefile_directory = \"~/Elsewhere\"\n");
    restore_now(&h, b.clone()).unwrap();
    assert_eq!(view(&h).changed, Some(false));
    assert!(restore_now(&h, b).unwrap().same);
    write(&h.home.join("Elsewhere/mGBA/Quest.srm"), b"played on");
    assert_eq!(view(&h).changed, Some(true));
}

/// What the question before restoring `backup` says of an emulated game's saves.
fn said_before(h: &Home, backup: &Path) -> Vec<String> {
    let got = job(h, Job::Newer { game: h.info(), backup: backup.to_path_buf() });
    let found = got.into_iter().find_map(|d| if let Done::Newer { found, .. } = d { Some(found) } else { None });
    found.expect("an answer").emulated
}

/// A save state that RetroArch loads by itself would bring back what a restore replaced.
#[test]
fn a_restore_says_that_retroarch_loads_a_save_state() {
    let h = quest();
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    assert_eq!(said_before(&h, &b), Vec::<String>::new(), "it doesn't, unless set to");
    write(&h.ra.join("retroarch.cfg"), b"savestate_auto_load = \"true\"\n");
    let said = said_before(&h, &b);
    assert!(said.len() == 1 && said[0].contains("load a save state when this game starts"), "{said:?}");
    write(&h.ra.join("saves/mGBA/Quest.srm"), b"played on");
    assert_eq!(restore_now(&h, b.clone()).unwrap().emulated, said, "and after one of several games'");
    // Set otherwise for this game alone.
    write(&h.ra.join("config/mGBA/Quest.cfg"), b"savestate_auto_load = \"false\"\n");
    assert_eq!(said_before(&h, &b), Vec::<String>::new());
}

/// RetroArch names a save after the game's file alone: a namesake on another console the same core
/// plays has the same one.
#[test]
fn a_save_file_two_games_share_is_said() {
    let mut h = quest();
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    let mut other = h.game.clone();
    other.id = h.game.id + 1;
    other.name = "Quest DX".into();
    let emu = other.emu.as_mut().unwrap();
    emu.platform = "nintendo_gameboycolor".into();
    emu.rom = write(&h.home.join("roms/gbc/quest.gbc"), b"rom");
    // The library knows it by its file's name, whatever its case; not one named otherwise.
    let mut third = other.clone();
    third.id += 1;
    third.emu.as_mut().unwrap().rom = write(&h.home.join("roms/gbc/Quest 2.gbc"), b"rom");
    let library = [h.game.clone(), other.clone(), third];
    let found = crate::saves::emu::Alike::of(&library).others(&h.game);
    assert_eq!(found.iter().map(|g| g.id).collect::<Vec<_>>(), [other.id]);

    // `quest.srm` is another file than `Quest.srm`.
    h.alike = vec![other.clone()];
    assert_eq!((view(&h).emulated, said_before(&h, &b)), (vec![], vec![]));
    other.emu.as_mut().unwrap().rom = write(&h.home.join("roms/gbc/Quest.gbc"), b"rom");
    h.alike = vec![other.clone()];
    let said = view(&h).emulated;
    assert!(said.len() == 1 && said[0].contains("Quest DX (Nintendo Game Boy Color)"), "{said:?}");
    assert_eq!(said_before(&h, &b), said);
    // With a folder for each console, each has its own again.
    write(&h.ra.join("retroarch.cfg"), b"sort_savefiles_by_content_enable = \"true\"\n");
    write(&h.ra.join("saves/gba/mGBA/Quest.srm"), b"save");
    assert_eq!((view(&h).folders.len(), view(&h).emulated), (1, vec![]));
}

/// Some cores save the whole disk with the changes in it: its backups hold the game, and the page
/// says so.
#[test]
fn a_save_that_is_the_whole_disk_is_said() {
    let side = 65_500;
    for (console, rom, core, folder, bytes, said) in [
        ("nintendo_famicom_disk", "fds/Quest.fds", "fceumm", "FCEUmm", 2 * side, true),
        ("nintendo_nes", "nes/Quest.fds", "fceumm", "FCEUmm", side, true),
        ("nintendo_nes", "nes/Quest.nes", "fceumm", "FCEUmm", side, false),
        ("nintendo_famicom_disk", "fds/Quest.fds", "nestopia", "Nestopia", 8_192, false),
        ("nintendo_64", "n64/Quest.z64", "parallel_n64", "ParaLLEl N64", 70_924_480, true),
        ("nintendo_64", "n64/Quest.z64", "parallel_n64", "ParaLLEl N64", 296_960, false),
    ] {
        let mut h = home(console, rom, &[core]);
        h.game.edits.emulator = Some("retroarch".into());
        let save = write(&h.ra.join("saves").join(folder).join("Quest.srm"), b"");
        fs::File::options().write(true).open(save).unwrap().set_len(bytes).unwrap();
        let v = view(&h);
        assert_eq!(v.folders.len(), 1, "{rom} {core}");
        assert_eq!(v.emulated.iter().any(|n| n.contains("copy of the whole game disk")), said, "{rom} {core} {bytes}");
    }
}

/// The same game on two PCs: RetroArch from a file on one, the Flatpak on the other, which keeps its saves in
/// another place.
#[test]
fn saves_go_from_one_retroarch_to_another_kind_of_it() {
    use super::pcs::{Ask, Came, What};
    use crate::saves::received::note::Stand;
    let ask = |h: &Home, what: What| job(h, Job::ForPc(Box::new(Ask { game: h.info(), what })));
    let (desk, mut lap) = (quest(), quest());
    fs::remove_file(lap.ra.join("saves/mGBA/Quest.srm")).unwrap();
    lap.reg.emulators[0].kind =
        crate::emulation::detect::InstallKind::Flatpak { app_id: "org.libretro.RetroArch".into() };
    let app = lap.home.join(".var/app/org.libretro.RetroArch/config/retroarch");
    fs::create_dir_all(app.parent().unwrap()).unwrap();
    fs::rename(&lap.ra, &app).unwrap();
    for c in &mut lap.reg.emulators[0].cores {
        *c = app.join("cores").join(c.file_name().unwrap());
    }
    lap.ra = app;
    for h in [&desk, &lap] {
        for f in ["saves/mGBA/Quest.srm", "saves/mGBA/Other.srm"] {
            if let Ok(f) = fs::File::options().write(true).open(h.ra.join(f)) {
                f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600)).unwrap();
            }
        }
    }
    let (reply, made) = crossbeam_channel::bounded(1);
    ask(&desk, What::Make { dir: desk.home.join("to"), known: None, reply });
    let made = made.try_recv().unwrap().unwrap().unwrap();
    let came = Came { zip: made.zip, state: made.state, held: made.held, note: None };
    let (reply, compared) = crossbeam_channel::bounded(1);
    ask(&lap, What::Compare { came: came.clone(), reply });
    let c = compared.try_recv().unwrap().unwrap();
    assert_eq!((c.stand, c.go), (Stand::Newer, vec![]));
    let (reply, taken) = crossbeam_channel::bounded(1);
    let ready: super::pcs::Ready = Arc::new(|| Ok(()));
    ask(&lap, What::Take { came: came.clone(), shown: c.shown, asked: false, ready, reply });
    assert_eq!(taken.try_recv().unwrap().unwrap().restored.written, 1);
    assert_eq!(read(&lap.ra.join("saves/mGBA/Quest.srm")), "save");
    // Another core there may not read it: nothing is put anywhere.
    fs::remove_file(lap.ra.join("saves/mGBA/Quest.srm")).unwrap();
    lap.game.edits.emulator_profile = Some("vbam".into());
    let (reply, compared) = crossbeam_channel::bounded(1);
    ask(&lap, What::Compare { came, reply });
    assert!(compared.try_recv().unwrap().is_err());
    assert!(!lap.ra.join("saves/VBA-M").exists() && !lap.ra.join("saves/mGBA/Quest.srm").exists());
}

/// PCSX2 with a memory card in a made-up home: the item that is backed up, and the card's file.
fn card_home() -> (Home, GameInfo, PathBuf) {
    use crate::saves::emu::{card, pcsx2, ps2card};
    let mut h = home("sony_playstation2", "ps2/Quest.iso", &[]);
    let kind = crate::emulation::detect::InstallKind::Binary { path: h.home.join("bin/pcsx2-qt") };
    h.reg.emulators = vec![pcsx2::tests::pcsx2(kind, "")];
    let file = write(&h.home.join(".config/PCSX2/memcards/Mcd001.ps2"), &a_card(1));
    let found = card::CardFile { path: file.clone(), name: "PCSX2 memory card 1".into(), on: card::On::Saves(None) };
    assert!(ps2card::read_file(&file).is_ok());
    let mut info = GameInfo::of(&card::item(&found, &pcsx2::CARDS, &h.home), &Default::default());
    // (The library's games: the card isn't one of them.)
    info.emu =
        Some(crate::saves::emu::EmuGame { game: Arc::new(card::item(&found, &pcsx2::CARDS, &h.home)), ..h.emu() });
    (h, info, file)
}

fn a_card(day: u8) -> Vec<u8> {
    crate::saves::emu::ps2card::tests::card(8, true, &[("BASLUS-12345QUEST", &[("save", 10, day)])])
}

/// PCSX2 started at any moment while a card is put back, also with the new one in its place already: the old card
/// is there again, whole.
#[test]
fn an_emulator_started_during_the_swap_gets_the_old_card() {
    let (h, card, file) = card_home();
    job(&h, Job::Backup { games: vec![card.clone()], kind: Kind::Manual, by_hand: true });
    let b = store::list_game(&h.home.join("backups"), &card.game, &Default::default()).remove(0).path;
    let exe = h.home.join("bin/pcsx2-qt");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::copy("/bin/sleep", &exe).unwrap();
    crate::test_support::chmod_exe(&exe);
    fs::write(&file, a_card(2)).unwrap();
    let open = std::rc::Rc::new(std::cell::RefCell::new(None));
    let mut stopped = 0;
    for nth in 1.. {
        let (mut n, exe, started) = (0, exe.clone(), open.clone());
        WHEN_LOOKED.set(Some(Box::new(move || {
            n += 1;
            if n == nth {
                *started.borrow_mut() = Some(self::started(std::process::Command::new(&exe).arg("60")));
            }
        })));
        let got = job(&h, Job::Restore { game: card.clone(), backup: b.clone(), agreed: vec![] });
        WHEN_LOOKED.set(None);
        let r = got.into_iter().find_map(|d| if let Done::Restored { result, .. } = d { Some(result) } else { None });
        let r = r.expect("a result");
        let Some(mut pcsx2) = open.borrow_mut().take() else {
            r.unwrap();
            break;
        };
        pcsx2.kill().unwrap();
        pcsx2.wait().unwrap();
        assert!(r.unwrap_err().contains("Close it first"), "{nth}");
        assert!(fs::read(&file).unwrap() == a_card(2), "{nth}");
        stopped += 1;
    }
    // Before the copy, before the swap, during it, and after the card's turn.
    assert_eq!(stopped, 4);
    assert!(fs::read(&file).unwrap() == a_card(1));
}

/// A game played in PCSX2 has no saves of its own to send, and that is said.
#[test]
fn a_game_that_saves_on_a_card_says_so_to_another_pc() {
    use crate::saves::received::{No, gather};
    let (h, ..) = card_home();
    assert_eq!(gather(&h.info(), &h.env(), None, &[], 1).err(), Some(No::OnCard));
}

/// Quest and Racer on a card kept as a folder, in place of [`card_home`]'s.
fn folder_card_home() -> (Home, GameInfo, PathBuf) {
    let (h, info, dir) = card_home();
    fs::remove_file(&dir).unwrap();
    crate::saves::emu::foldercard::tests::card(&dir, "q1", "r1");
    (h, info, dir)
}

fn back_up_card(h: &Home, card: &GameInfo) -> Outcome {
    let got = job(h, Job::Backup { games: vec![card.clone()], kind: Kind::Manual, by_hand: true });
    let of = |d| if let Done::BackedUp { mut results, .. } = d { Some(results.remove(0).2) } else { None };
    got.into_iter().find_map(of).expect("a result")
}

fn card_backups(h: &Home, card: &GameInfo) -> Vec<store::Backup> {
    store::list_game(&h.home.join("backups"), &card.game, &Default::default())
}

#[test]
fn a_card_kept_as_a_folder_is_backed_up_whole_or_not_at_all() {
    let (h, card, dir) = folder_card_home();
    write(&dir.join("_pcsx2_deleted_BASLUS-1OLD/save"), b"gone");
    write(&dir.join("notes.txt"), b"x");
    assert!(matches!(back_up_card(&h, &card), Outcome::Made(_)));
    let b = card_backups(&h, &card).remove(0).path;
    let index = archive::verify(&b).unwrap();
    let rels: Vec<&str> = index.files.iter().map(|f| f.rel.as_str()).collect();
    assert_eq!(
        rels,
        [
            "Mcd001.ps2/BADATA-SYSTEM/BXDATA-SYSTEM",
            "Mcd001.ps2/BADATA-SYSTEM/_pcsx2_index",
            "Mcd001.ps2/BASLUS-12345QUEST/_pcsx2_index",
            "Mcd001.ps2/BASLUS-12345QUEST/icon.sys",
            "Mcd001.ps2/BASLUS-12345QUEST/save",
            "Mcd001.ps2/BESLES-54321RACER/_pcsx2_index",
            "Mcd001.ps2/BESLES-54321RACER/save",
            "Mcd001.ps2/_pcsx2_superblock",
        ]
    );
    assert_eq!(index.roots.len(), 1);
    assert_eq!(back_up_card(&h, &card), Outcome::Same);
    // A link in it: nothing of the card, rather than a part.
    write(&dir.join("BASLUS-12345QUEST/save"), b"q2");
    std::os::unix::fs::symlink("/dev/null", dir.join("BASLUS-12345QUEST/link")).unwrap();
    assert!(!matches!(back_up_card(&h, &card), Outcome::Made(_)));
    assert_eq!(card_backups(&h, &card).len(), 1);
    fs::remove_file(dir.join("BASLUS-12345QUEST/link")).unwrap();
    assert!(matches!(back_up_card(&h, &card), Outcome::Made(_)));
}

/// Its files are read one after the other: one written meanwhile would make a card that never was.
#[test]
fn a_folder_card_written_to_while_it_is_copied_makes_no_backup() {
    let (h, card, dir) = folder_card_home();
    // `times`: how often a game saves right when a copy is made. (It is tried twice.)
    let saves = |times: u8| {
        let (new, mut n) = (dir.join("BASLUS-77777NEW"), 0);
        BEFORE_WRITING.set(Some(Box::new(move || {
            n += 1;
            if n <= times {
                write(&new.join(format!("save{n}")), b"x");
            }
        })));
        let got = back_up_card(&h, &card);
        BEFORE_WRITING.set(None);
        got
    };
    assert_eq!(saves(2), Outcome::Failed("the memory card changed while it was copied".into()));
    assert!(card_backups(&h, &card).is_empty());
    fs::remove_file(dir.join("BASLUS-77777NEW/save1")).unwrap();
    let got = saves(1);
    assert!(matches!(got, Outcome::Made(_)), "{got:?}");
    let index = archive::verify(&card_backups(&h, &card).remove(0).path).unwrap();
    let new = index.files.iter().filter(|f| f.rel.starts_with("Mcd001.ps2/BASLUS-77777NEW/save"));
    assert_eq!(new.count(), 2, "the second look has them all");
}

fn restore_card(h: &Home, card: &GameInfo, backup: &Path) -> Result<restore::Restored, String> {
    let got = job(h, Job::Restore { game: card.clone(), backup: backup.into(), agreed: vec![] });
    let of = |d| if let Done::Restored { result, .. } = d { Some(result) } else { None };
    got.into_iter().find_map(of).expect("an answer")
}

use crate::saves::emu::foldercard::{list, sums, tests as made};

/// The card is the backup's then: also what was saved since goes, and comes back with the copy made first.
#[test]
fn a_card_kept_as_a_folder_goes_back_whole() {
    let (h, card, dir) = folder_card_home();
    let beside = write(&dir.with_file_name("Mcd002.ps2"), b"another card");
    let was = (sums(&dir).unwrap(), list(&dir).unwrap());
    back_up_card(&h, &card);
    let b = card_backups(&h, &card).remove(0).path;
    // Quest saved on, Racer was deleted (as PCSX2 does it), two more were made.
    made::save(&dir, made::QUEST, &[("icon.sys", "icon"), ("save", "q2"), ("more/deep", "x")]);
    fs::rename(dir.join(made::RACER), dir.join(format!("_pcsx2_deleted_{}", made::RACER))).unwrap();
    made::save(&dir, "BASLUS-77777NEW", &[("save", "n")]);
    write(&dir.join("BASLUS-88888MORE/_pcsx2_meta/save"), b"x");
    fs::create_dir_all(dir.join("BASLUS-88888MORE/empty")).unwrap();
    write(&dir.join("notes.txt"), b"mine");
    let since = sums(&dir).unwrap();
    let r = restore_card(&h, &card, &b).unwrap();
    assert_eq!((sums(&dir).unwrap(), list(&dir).unwrap()), was, "and no empty folder, which would be a broken save");
    let deleted = dir.join(format!("_pcsx2_deleted_{}", made::RACER)).join("save");
    assert_eq!((read(&deleted), read(&dir.join("notes.txt"))), ("r1".into(), "mine".into()));
    assert_eq!(read(&beside), "another card");
    assert_eq!(restore_card(&h, &card, &b).unwrap(), restore::Restored { same: true, ..Default::default() });
    // The copy from before is a whole card too.
    let undo = r.undo.expect("a copy");
    restore_card(&h, &card, &undo).unwrap();
    assert_eq!(sums(&dir).unwrap(), since);
    // Gone altogether.
    fs::remove_dir_all(&dir).unwrap();
    restore_card(&h, &card, &b).unwrap();
    assert_eq!(sums(&dir).unwrap(), was.0);
}

/// A backup of a card without its first block leaves the one here, and the copy made before is a whole card all the
/// same. An empty save's folder goes also when nothing else is to do.
#[test]
fn the_copy_made_before_has_the_cards_first_block() {
    let (h, card, dir) = folder_card_home();
    let block = dir.join("_pcsx2_superblock");
    fs::remove_file(&block).unwrap();
    back_up_card(&h, &card);
    let b = card_backups(&h, &card).remove(0).path;
    write(&block, &made::superblock());
    write(&dir.join(made::QUEST).join("save"), b"q2");
    let undo = restore_card(&h, &card, &b).unwrap().undo.expect("a copy");
    assert!(fs::read(&block).unwrap() == made::superblock());
    let has = archive::verify(&undo).unwrap();
    assert!(has.files.iter().any(|f| f.rel == "Mcd001.ps2/_pcsx2_superblock"));
    fs::create_dir_all(dir.join("BASLUS-88888MORE/empty")).unwrap();
    assert!(restore_card(&h, &card, &b).unwrap().same);
    assert!(!dir.join("BASLUS-88888MORE").exists());
}

/// A restore was cut off and can't be finished yet, as a game runs: the card is part old and part new, so there is
/// no backup of it meanwhile.
#[test]
fn a_card_half_restored_isnt_backed_up() {
    let (h, card, dir) = folder_card_home();
    back_up_card(&h, &card);
    let b = card_backups(&h, &card).remove(0).path;
    write(&dir.join(made::QUEST).join("save"), b"q2");
    let journals = h.home.join("lodestar/data/save-backups");
    restore::cut_off(&b, &h.home.join("backups"), &journals, &h.home);
    let env = Env { data: h.home.join("lodestar/data"), ..h.env() };
    let folder = h.home.join("other");
    let mut made = vec![];
    let mut now = || {
        let (mut seen, mut unread) = (vec![], vec![]);
        back_up_into(&card, &env, None, &folder, Kind::Manual, 1, &[], &mut made, &mut seen, &mut unread)
    };
    let got = now();
    assert!(matches!(&got, Outcome::Failed(why) if why.contains("interrupted")), "{got:?}");
    assert!(restore::recover(&journals, &|_| Ok(())).unwrap().settled);
    assert!(matches!(now(), Outcome::Made(_)));
}

/// PCSX2 run by another file than the one Lodestar knows, and any program with one of the card's files open, also one
/// the backup doesn't have: nothing goes back meanwhile.
#[test]
fn a_card_waits_for_whatever_may_write_to_it() {
    let (h, card, dir) = folder_card_home();
    back_up_card(&h, &card);
    let b = card_backups(&h, &card).remove(0).path;
    made::save(&dir, made::QUEST, &[("save", "q2")]);
    let new = write(&dir.join("BASLUS-77777NEW/save"), b"n");
    let was = sums(&dir).unwrap();
    let exe = h.home.join("store/pcsx2-qt");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::copy("/bin/sleep", &exe).unwrap();
    crate::test_support::chmod_exe(&exe);
    let mut wrapped = std::process::Command::new(&exe);
    wrapped.env("HOME", &h.home);
    let mut other = std::process::Command::new("sleep");
    other.stdin(fs::File::open(&new).unwrap());
    for (mut c, what) in [(wrapped, "PCSX2"), (other, "a file of the card open")] {
        let mut open = started(c.arg("60"));
        let got = restore_card(&h, &card, &b);
        open.kill().unwrap();
        open.wait().unwrap();
        assert!(got.as_ref().is_err_and(|e| e.contains("Close it first")), "{what}: {got:?}");
        assert_eq!(sums(&dir).unwrap(), was, "{what}");
    }
    restore_card(&h, &card, &b).unwrap();
}

/// A card's file and a card's folder may have one name and place, and then one list of backups.
#[test]
fn a_card_of_one_kind_never_replaces_one_of_the_other() {
    let (h, card, file) = card_home();
    back_up_card(&h, &card);
    let of_file = card_backups(&h, &card).remove(0).path;
    let of_file = {
        let to = of_file.with_file_name("2026-01-01_10-00-00.zip");
        fs::rename(of_file, &to).unwrap();
        to
    };
    fs::remove_file(&file).unwrap();
    made::card(&file, "q1", "r1");
    let was = sums(&file).unwrap();
    let why = restore_card(&h, &card, &of_file).unwrap_err();
    assert!(why.contains("kept as a file, and the card here is a folder"), "{why}");
    assert_eq!(sums(&file).unwrap(), was);
    back_up_card(&h, &card);
    let of_folder = card_backups(&h, &card).remove(0).path;
    assert_ne!(of_folder, of_file);
    fs::remove_dir_all(&file).unwrap();
    write(&file, &a_card(2));
    let why = restore_card(&h, &card, &of_folder).unwrap_err();
    assert!(why.contains("kept as a folder, and the card here is a file"), "{why}");
    assert!(fs::read(&file).unwrap() == a_card(2));
    // Moved away, as it says: either goes back.
    fs::rename(&file, file.with_extension("old")).unwrap();
    restore_card(&h, &card, &of_folder).unwrap();
    assert_eq!(sums(&file).unwrap(), was);
}

/// Whatever is written to the card from the first look on: it is left as whoever wrote it left it, whole.
#[test]
fn a_folder_card_written_to_during_a_restore_is_left_alone() {
    let (h, card, dir) = folder_card_home();
    back_up_card(&h, &card);
    let b = card_backups(&h, &card).remove(0).path;
    let since = |dir: &Path| {
        made::save(dir, made::QUEST, &[("icon.sys", "icon"), ("save", "q2")]);
        made::save(dir, "BASLUS-77777NEW", &[("save", "n")]);
    };
    let mut stopped = 0;
    for nth in 1.. {
        since(&dir);
        let was = sums(&dir).unwrap();
        let (mut n, to) = (0, dir.join("BASLUS-99999LATE/save"));
        WHEN_LOOKED.set(Some(Box::new(move || {
            n += 1;
            if n == nth {
                write(&to, b"late");
            }
        })));
        let got = restore_card(&h, &card, &b);
        WHEN_LOOKED.set(None);
        if !dir.join("BASLUS-99999LATE").exists() {
            got.unwrap();
            break;
        }
        assert!(got.unwrap_err().contains("written to just now"), "{nth}");
        fs::remove_dir_all(dir.join("BASLUS-99999LATE")).unwrap();
        assert_eq!(sums(&dir).unwrap(), was, "{nth}");
        stopped += 1;
    }
    // Before the copy, before the swap, and before each of three files and after the last one.
    assert!(stopped >= 6, "{stopped}");
}

#[test]
fn a_folder_card_that_cant_be_read_is_not_replaced() {
    let (h, card, dir) = folder_card_home();
    back_up_card(&h, &card);
    let b = card_backups(&h, &card).remove(0).path;
    write(&dir.join("BASLUS-12345QUEST/save"), b"q2");
    std::os::unix::fs::symlink("/dev/null", dir.join("BASLUS-12345QUEST/link")).unwrap();
    assert!(restore_card(&h, &card, &b).unwrap_err().contains("can't be read"));
    assert_eq!(read(&dir.join("BASLUS-12345QUEST/save")), "q2");
}

/// An emulator with a folder for each save, by whole jobs: only the game's folders, all of what is in them.
#[test]
fn a_folder_of_the_games_own_comes_back_and_no_other() {
    let mut h = madeup_home();
    let saves = h.home.join("MadeUp/SAVES");
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let b = newest(&h);
    assert_eq!((b.files, archive::read_index(&b.path).unwrap().cores), (3, vec!["MadeUp".to_string()]));
    assert_eq!(back_up_now(&h, Kind::Timed), Outcome::Same);
    let (own, other) = (saves.join("TEST12345DATA00/PARAM.SFO"), saves.join("TEST54321DATA00/PARAM.SFO"));
    fs::write(&own, b"worse").unwrap();
    fs::write(&other, b"played on").unwrap();
    fs::remove_dir_all(saves.join("TEST12345SYS")).unwrap();
    assert_eq!(view(&h).changed, Some(true));
    restore_now(&h, b.path.clone()).unwrap();
    assert_eq!((read(&own), read(&other)), ("save".into(), "played on".into()));
    assert_eq!(read(&saves.join("TEST12345SYS/a.iso")), "save");
    // Files made since go, as in the emulator the save would be part old and part new. The copy has them.
    write(&saves.join("TEST12345DATA00/since/new"), b"since");
    fs::remove_file(saves.join("TEST12345DATA00/setup.ini")).unwrap();
    write(&saves.join("TEST12345SLOT2/a"), b"another save, which the backup knows nothing of");
    let undo = restore_now(&h, b.path.clone()).unwrap().undo.expect("a copy");
    assert!(!saves.join("TEST12345DATA00/since").exists() && saves.join("TEST12345SLOT2/a").exists());
    assert_eq!(read(&saves.join("TEST12345DATA00/setup.ini")), "save");
    restore_now(&h, undo).unwrap();
    assert_eq!(read(&saves.join("TEST12345DATA00/since/new")), "since");
    assert!(!saves.join("TEST12345DATA00/setup.ini").exists());
    // On a new computer nothing is there yet.
    fs::remove_dir_all(h.home.join("MadeUp")).unwrap();
    restore_now(&h, b.path.clone()).unwrap();
    assert!(read(&own) == "save" && !other.exists());
    // Another game's number: nothing is put anywhere.
    h.game.emu.as_mut().unwrap().serial = Some("TEST99999".into());
    fs::write(&own, b"since").unwrap();
    let why = restore_now(&h, b.path).unwrap_err();
    assert!(why.contains("can't tell where Quest's saves"), "{why}");
    assert_eq!(read(&own), "since");
}

/// A 3DS game whose number can't be read, in Azahar.
fn unnumbered() -> Home {
    let mut h = home("nintendo_3ds", "3ds/Quest.rom", &[]);
    h.install("azahar", "Azahar", InstallKind::Binary { path: h.home.join("bin/azahar") });
    h.game.source_id = "quest".into();
    h
}

/// A folder the player added for such a game goes back there as it was then, and nowhere else.
#[test]
fn an_added_save_folder_comes_back_whole_and_only_there() {
    const DATA: &str = "sd/Nintendo 3DS/0/0/title/00040000/00ab12cd/data";
    let mut h = unnumbered();
    let dir = h.home.join(DATA);
    let its = |h: &Home| whole::list(&h.home.join(DATA), &[]).unwrap();
    write(&dir.join("00000001/save"), b"then");
    fs::create_dir_all(dir.join("empty")).unwrap();
    write(&dir.join("../content/00000000.app"), b"the game");
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::NoSaves { .. }));
    let v = view(&h);
    assert!(v.hint.is_some_and(|h| !h.file && h.text.contains("Add folder…")) && v.not_its.is_empty());
    // One around it isn't taken, and that is said.
    h.own = vec![dir.parent().unwrap().to_path_buf()];
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::NoSaves { .. }));
    let v = view(&h);
    assert!(v.not_its.len() == 1 && v.not_its[0].0 == h.own[0] && v.own_missing == h.own, "{:?}", v.not_its);
    let note = crate::saves_app::page_note(&v, &h.home).unwrap();
    assert!(note.contains("/00ab12cd: this isn't the save folder of one game, so it isn't backed up."), "{note}");
    h.own = vec![dir.clone()];
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let (b, then) = (newest(&h), its(&h));
    assert_eq!((b.files, view(&h).changed, view(&h).own_missing), (1, Some(false), vec![]));
    // What was made since goes, the empty folder comes back, and all of what was here is copied first.
    write(&dir.join("00000001/save"), b"since");
    write(&dir.join("new/more"), b"since");
    fs::remove_dir(dir.join("empty")).unwrap();
    let since = its(&h);
    restore_now(&h, b.path.clone()).unwrap();
    assert_eq!((its(&h), read(&dir.join("00000001/save"))), (then.clone(), "then".into()));
    let all = store::list_game(&h.home.join("backups"), &h.info().game, &Default::default());
    let undo = all.into_iter().find(|b| b.kind == Kind::BeforeRestore).expect("the copy made first");
    restore_now(&h, undo.path).unwrap();
    assert_eq!((its(&h), read(&dir.join("00000001/save"))), (since, "since".into()));
    // Also once it is gone.
    fs::remove_dir_all(&dir).unwrap();
    restore_now(&h, b.path.clone()).unwrap();
    assert_eq!((its(&h), read(&dir.join("../content/00000000.app"))), (then.clone(), "the game".into()));
    // Not when it is the game's no more, nor to another one.
    let other = h.home.join(DATA.replace("sd/", "sd2/"));
    write(&other.join("00000001/save"), b"other");
    for own in [vec![], vec![other.clone()]] {
        h.own = own;
        let why = restore_now(&h, b.path.clone()).unwrap_err();
        assert!(why.contains("can't tell where") && why.contains(&format!("add {} (", dir.display())), "{why}");
        assert_eq!(read(&other.join("00000001/save")), "other");
    }
    // On another PC: only once the same folder is added there.
    let mut there = unnumbered();
    let backup = there.home.join("backups/brought.zip");
    fs::create_dir_all(backup.parent().unwrap()).unwrap();
    fs::copy(&b.path, &backup).unwrap();
    assert!(restore_now(&there, backup.clone()).unwrap_err().contains("can't tell where"));
    assert!(!there.home.join("sd").exists());
    there.own = vec![there.home.join(DATA)];
    restore_now(&there, backup).unwrap();
    assert_eq!(its(&there), then);
}

/// A PlayStation 3 or PSP save that lost what the console writes with each comes back from a backup that has it.
#[test]
fn a_damaged_save_of_any_name_comes_back() {
    for (def, platform, all) in
        [("rpcs3", "sony_playstation3", "home/00000001/savedata"), ("ppsspp", "sony_psp", "PSP/SAVEDATA")]
    {
        let mut h = home(platform, "x/Quest.rom", &[]);
        h.install(def, def, InstallKind::Binary { path: h.home.join("bin/emulator") });
        h.game.source_id = "quest".into();
        let dir = h.home.join(all).join("QUEST_SAVE");
        write(&dir.join("PARAM.SFO"), b"sfo");
        write(&dir.join("data"), b"then");
        h.own = vec![dir.clone()];
        assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)), "{def}");
        let b = newest(&h).path;
        fs::remove_file(dir.join("PARAM.SFO")).unwrap();
        fs::write(dir.join("data"), b"broken").unwrap();
        let v = view(&h);
        assert!(h.found().is_empty() && v.not_its.len() == 1 && v.not_its[0].1.contains("PARAM.SFO"), "{def}");
        let undo = restore_now(&h, b.clone()).unwrap().undo.unwrap();
        assert_eq!((read(&dir.join("PARAM.SFO")), read(&dir.join("data"))), ("sfo".into(), "then".into()), "{def}");
        restore_now(&h, undo.clone()).unwrap();
        assert!(!dir.join("PARAM.SFO").exists() && read(&dir.join("data")) == "broken", "{def}");
        // (That copy doesn't say that it is a save.)
        assert!(restore_now(&h, undo).is_err(), "{def}");
        restore_now(&h, b).unwrap();
        assert_eq!(read(&dir.join("data")), "then", "{def}");
    }
}

/// Cemu's folder of a game has one for each account: what was backed up as a whole goes back once its number is known,
/// and the other way round.
#[test]
fn a_wii_u_games_added_folder_and_its_accounts_go_back_as_each_other() {
    const XML: &str = "<?xml version=\"1.0\"?><app><title_id type=\"hexBinary\">000500001010ab00</title_id></app>";
    let mut h = home("nintendo_wiiu", "wiiu/Quest/code/quest.rpx", &[]);
    h.install("cemu", "Cemu", InstallKind::Binary { path: h.home.join("bin/cemu") });
    h.game.source_id = "quest".into();
    let user = h.home.join(".local/share/Cemu/mlc01/usr/save/00050000/1010ab00/user");
    let xml = h.home.join("roms/wiiu/Quest/code/app.xml");
    let all = ["80000001", "80000005", "common"].map(|a| user.join(a).join("game.sav"));
    let set = |to: &str| all.iter().for_each(|f| drop(write(f, to.as_bytes())));
    let now = || all.iter().map(|f| read(f)).collect::<Vec<_>>();
    set("whole");
    h.own = vec![user.clone()];
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let whole = newest(&h).path;
    // The number is known now. The folder still counts as a whole, with the account that was deleted.
    write(&xml, XML.as_bytes());
    assert_eq!((h.found().len(), view(&h).own_missing), (3, vec![]));
    assert!(h.emu().saves(&h.own).restore_notes().is_empty());
    set("since");
    restore_now(&h, whole.clone()).unwrap();
    assert_eq!(now(), ["whole"; 3]);
    // Taken off the list, only its accounts and what they share count, and the answer says what to do.
    h.own.clear();
    set("accounts");
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let accounts = newest(&h).path;
    assert_eq!(h.found().len(), 2);
    assert!(restore_now(&h, whole).is_err());
    assert_eq!(now(), ["accounts"; 3]);
    // The number isn't known any more: they go back into the added folder, and the rest there stays.
    fs::remove_file(xml).unwrap();
    h.own = vec![user];
    set("since");
    restore_now(&h, accounts).unwrap();
    assert_eq!(now(), ["accounts", "since", "accounts"]);
}

/// An added folder of Cemu's whose accounts are known: a restore leaves one the backup has nothing of alone, and
/// something odd in one doesn't stop the backup of the others.
#[test]
fn an_added_folders_accounts_dont_cost_each_other_their_saves() {
    const XML: &str = "<?xml version=\"1.0\"?><app><title_id type=\"hexBinary\">000500001010ab00</title_id></app>";
    let mut h = home("nintendo_wiiu", "wiiu/Quest/code/quest.rpx", &[]);
    h.install("cemu", "Cemu", InstallKind::Binary { path: h.home.join("bin/cemu") });
    h.game.source_id = "quest".into();
    write(&h.home.join("roms/wiiu/Quest/code/app.xml"), XML.as_bytes());
    let mlc = h.home.join(".local/share/Cemu/mlc01");
    let user = mlc.join("usr/save/00050000/1010ab00/user");
    let account = |a: &str| fs::create_dir_all(mlc.join("usr/save/system/act").join(a)).unwrap();
    h.own = vec![user.clone()];
    account("80000001");
    let first = write(&user.join("80000001/game.sav"), b"then");
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let b = newest(&h).path;
    // Someone else plays too.
    account("80000002");
    let second = write(&user.join("80000002/game.sav"), b"second");
    fs::write(&first, b"since").unwrap();
    write(&user.join("80000001/new.sav"), b"since");
    // (Said before, but not of an account without saves.)
    let stay = |h: &Home, b: &Path| said_before(h, b).iter().any(|l| l.contains("stay as they are"));
    assert!(stay(&h, &b));
    // (Not one Lodestar doesn't know as an account's: the folder goes back whole but for the others.)
    let old = write(&user.join("80000005/game.sav"), b"deleted");
    let said = said_before(&h, &b).into_iter().find(|l| l.contains("stay as they are")).unwrap();
    assert!(said.contains("/80000002.") && !said.contains("80000005"), "{said}");
    fs::remove_dir_all(old.parent().unwrap()).unwrap();
    fs::rename(&second, h.home.join("away")).unwrap();
    assert!(!stay(&h, &b));
    fs::rename(h.home.join("away"), &second).unwrap();
    // The same where the folder isn't added.
    let own = std::mem::take(&mut h.own);
    assert!(stay(&h, &b));
    h.own = own;
    let undo = restore_now(&h, b).unwrap().undo.unwrap();
    assert_eq!((read(&first), read(&second)), ("then".into(), "second".into()));
    assert!(!user.join("80000001/new.sav").exists());
    restore_now(&h, undo).unwrap();
    assert_eq!((read(&first), read(&second)), ("since".into(), "second".into()));
    // A link in the saves of an account that is gone.
    write(&user.join("80000005/game.sav"), b"gone");
    std::os::unix::fs::symlink(&first, user.join("80000005/link")).unwrap();
    assert_eq!(h.found().len(), 3);
    let note = |h: &Home| crate::saves_app::page_note(&view(h), &h.home).unwrap_or_default();
    let still = "only backed up whole. The accounts in it that Lodestar knows are still backed up.";
    assert!(note(&h).ends_with(still), "{}", note(&h));
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let b = store::list_game(&h.home.join("backups"), &h.info().game, &Default::default());
    let b = b.into_iter().find(|b| b.kind == Kind::Manual && b.files == 3).expect("those of the two accounts").path;
    fs::write(&second, b"later").unwrap();
    restore_now(&h, b).unwrap();
    assert_eq!((read(&second), read(&user.join("80000005/game.sav"))), ("second".into(), "gone".into()));
}

/// With a folder the player added in the same backup, what Lodestar found itself still goes where the game saves now.
#[test]
fn an_added_folder_doesnt_hold_back_the_saves_beside_it() {
    let mut h = home("sony_playstation3", "x/Quest.rom", &[]);
    h.install("rpcs3", "RPCS3", InstallKind::Binary { path: h.home.join("bin/rpcs3") });
    h.game.emu.as_mut().unwrap().serial = Some("TEST-12345".into());
    let all = h.home.join(".config/rpcs3/dev_hdd0/home/00000001/savedata");
    for d in ["TEST12345A", "TEST99999A"] {
        write(&all.join(d).join("PARAM.SFO"), b"then");
    }
    h.own = vec![all.join("TEST99999A")];
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let b = newest(&h).path;
    fs::write(all.join("TEST99999A/PARAM.SFO"), b"since").unwrap();
    let drive = h.home.join("new/dev_hdd0");
    fs::create_dir_all(drive.join("home/00000001/savedata")).unwrap();
    let yml = format!("$(EmulatorDir): \"\"\n/dev_hdd0/: {}/\n", drive.display());
    write(&h.home.join(".config/rpcs3/vfs.yml"), yml.as_bytes());
    restore_now(&h, b).unwrap();
    assert_eq!(read(&drive.join("home/00000001/savedata/TEST12345A/PARAM.SFO")), "then");
    assert_eq!(read(&all.join("TEST99999A/PARAM.SFO")), "then");
}

/// One of two added folders is taken off again: a backup of both puts the other back and leaves that one as it is, which
/// is said, and what to do for it too.
#[test]
fn an_added_folder_that_was_taken_off_doesnt_hold_back_the_others() {
    for (def, platform, all) in [
        ("rpcs3", "sony_playstation3", ".config/rpcs3/dev_hdd0/home/00000001/savedata"),
        ("ppsspp", "sony_psp", ".config/ppsspp/PSP/SAVEDATA"),
    ] {
        for serial in [None, Some("TEST-12345")] {
            let mut h = home(platform, "x/Quest.rom", &[]);
            h.install(def, def, InstallKind::Binary { path: h.home.join("bin/emulator") });
            h.game.source_id = "quest".into();
            h.game.emu.as_mut().unwrap().serial = serial.map(Into::into);
            let all = h.home.join(all);
            let save = |n: &str| all.join(n).join("PARAM.SFO");
            let (one, two) = (all.join("TEST99999A"), all.join("TEST88888A"));
            for d in ["TEST99999A", "TEST88888A"] {
                write(&save(d), b"then");
            }
            h.own = vec![one.clone(), two.clone()];
            assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)), "{def} {serial:?}");
            let b = newest(&h).path;
            for d in ["TEST99999A", "TEST88888A"] {
                fs::write(save(d), b"since").unwrap();
            }
            write(&two.join("more"), b"since");
            h.own = vec![one.clone()];
            let r = restore_now(&h, b.clone()).unwrap();
            assert_eq!((read(&save("TEST99999A")), read(&save("TEST88888A"))), ("then".into(), "since".into()));
            assert_eq!(read(&two.join("more")), "since", "{def}");
            assert_eq!(r.left, [(two.clone(), crate::saves::aim::Why::NotAdded { there: true })], "{def} {serial:?}");
            // Neither is on the list: nothing is changed, and that is why.
            h.own = vec![];
            let why = restore_now(&h, b.clone()).unwrap_err();
            assert!(why.contains(" (Advanced → Add folder…)") && !why.contains("other names"), "{why}");
            assert_eq!(read(&save("TEST88888A")), "since");
            // Added again, both go back.
            h.own = vec![two.clone(), one.clone()];
            assert_eq!(restore_now(&h, b).unwrap().left, []);
            assert_eq!((read(&save("TEST88888A")), two.join("more").exists()), ("then".into(), false), "{def}");
        }
    }
}

/// The same in Ryujinx, whose numbered folders are nothing to put saves in unless they are known as the game's.
#[test]
fn a_ryujinx_folder_that_was_taken_off_doesnt_hold_back_the_other() {
    let mut h = home("nintendo_switch", "x/Quest.nsp", &[]);
    h.install("ryujinx", "Ryujinx", InstallKind::Binary { path: h.home.join("bin/ryujinx") });
    h.game.source_id = "quest".into();
    let all = h.home.join(".config/Ryujinx/bis/user/save");
    let two = ["0000000000000001/0", "0000000000000002/0"].map(|n| all.join(n));
    let set = |to: &str| two.iter().for_each(|d| drop(write(&d.join("save"), to.as_bytes())));
    set("then");
    h.own = two.to_vec();
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let b = newest(&h).path;
    set("since");
    h.own.pop();
    assert_eq!(restore_now(&h, b).unwrap().left.len(), 1);
    assert_eq!(two.map(|d| read(&d.join("save"))), ["then", "since"]);
}

/// The emulator's folder moved, and the added one with it: the backup's place for that isn't there to be added.
#[test]
fn an_added_folder_that_moved_away_is_said_to_be_gone() {
    let mut h = home("sony_playstation3", "x/Quest.rom", &[]);
    h.install("rpcs3", "RPCS3", InstallKind::Binary { path: h.home.join("bin/rpcs3") });
    h.game.emu.as_mut().unwrap().serial = Some("TEST-12345".into());
    let (old, new) = (h.home.join(".config/rpcs3/dev_hdd0"), h.home.join("drive"));
    const ALL: &str = "home/00000001/savedata";
    for d in ["TEST12345A", "TEST99999A"] {
        write(&old.join(ALL).join(d).join("PARAM.SFO"), b"then");
    }
    h.own = vec![old.join(ALL).join("TEST99999A")];
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let b = newest(&h).path;
    fs::rename(&old, &new).unwrap();
    let yml = format!("$(EmulatorDir): \"\"\n/dev_hdd0/: {}/\n", new.display());
    write(&h.home.join(".config/rpcs3/vfs.yml"), yml.as_bytes());
    h.own = vec![new.join(ALL).join("TEST99999A")];
    let left = restore_now(&h, b).unwrap().left;
    assert_eq!(left, [(old.join(ALL).join("TEST99999A"), crate::saves::aim::Why::NotAdded { there: false })]);
    let line = left[0].1.line("there");
    assert!(line.contains("by hand") && !line.contains("Add folder"), "{line}");
    assert!(!old.exists());
}

/// A game that was started from a desktop shortcut runs in a program of its own: nothing is restored until it ends.
#[test]
fn a_restore_waits_for_a_game_started_from_a_shortcut() {
    let h = quest();
    back_up_now(&h, Kind::Manual);
    let (b, save) = (newest(&h).path, h.ra.join("saves/mGBA/Quest.srm"));
    let then = read(&save);
    fs::write(&save, b"played on").unwrap();
    let dir = h.home.join("lodestar/data/save-backups");
    let game = crate::saves::turn::playing(&dir, std::time::Duration::ZERO, || {}).unwrap();
    assert!(restore_now(&h, b.clone()).unwrap_err().contains("started from a shortcut"));
    assert_eq!(read(&save), "played on");
    drop(game);
    restore_now(&h, b).unwrap();
    assert_eq!(read(&save), then);
}

/// A restore hangs early, and a game from a shortcut goes ahead, is played and closed: then what it saved stays.
#[test]
fn a_restore_that_hung_doesnt_replace_what_was_played_since() {
    use crate::saves::turn;
    use std::os::unix::ffi::OsStrExt;
    let h = quest();
    back_up_now(&h, Kind::Manual);
    let (b, save) = (newest(&h).path, h.ra.join("saves/mGBA/Quest.srm"));
    let dir = h.home.join("lodestar/data/save-backups");
    // (Reading a pipe waits until someone writes to it.)
    let pipe = dir.join("restored-by-hand.json");
    let c = std::ffi::CString::new(pipe.as_os_str().as_bytes()).unwrap();
    // SAFETY: a path that ends in a zero byte.
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    let short = std::time::Duration::from_millis(100);
    let r = std::thread::scope(|s| {
        let restore = s.spawn(|| restore_now(&h, b.clone()));
        while turn::restoring(&dir).is_some() {
            assert!(!restore.is_finished());
            std::thread::sleep(short);
        }
        let game = turn::playing(&dir, short, || {}).expect("it goes ahead");
        fs::write(&save, b"played since").unwrap();
        drop(game);
        fs::write(&pipe, b"{}").unwrap();
        restore.join().unwrap()
    });
    assert!(r.unwrap_err().contains(turn::TOO_LONG));
    assert_eq!(read(&save), "played since");
    restore_now(&h, b).unwrap();
    assert_ne!(read(&save), "played since");
}

/// Whose folder an added one is in is said too, where the number may be another user's since.
#[test]
fn an_added_folder_that_is_another_users_now_is_said() {
    for (def, platform, user, file) in [
        ("vita3k", "sony_vita", "ux0/user/00", "user.xml"),
        ("rpcs3", "sony_playstation3", "dev_hdd0/home/00000001", "localusername"),
    ] {
        let mut h = home(platform, "x/Quest.rom", &[]);
        h.install(def, def, InstallKind::Binary { path: h.home.join("bin/emulator") });
        h.game.source_id = "quest".into();
        let user = h.home.join(user);
        let name = |n: &str| {
            let text = if def == "vita3k" { format!("<user id=\"00\" name=\"{n}\"/>") } else { n.to_string() };
            write(&user.join(file), text.as_bytes());
        };
        let save = write(&user.join("savedata/TEST12345/a"), b"then");
        name("Eve");
        h.own = vec![save.parent().unwrap().to_path_buf()];
        assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)), "{def}");
        let index = archive::read_index(&newest(&h).path).unwrap();
        fs::write(&save, b"since").unwrap();
        let said = || {
            let places = find::places(&h.info(), &h.env(), None);
            users_said(&places, &index, &index.roots, &[])
        };
        assert_eq!(said(), Vec::<String>::new(), "{def}");
        name("Adam");
        let said = said();
        assert!(said.len() == 1 && said[0].starts_with("The saves of Eve (user 0"), "{def}: {said:?}");
        assert!(said[0].contains("go to Adam (user 0"), "{def}: {said:?}");
    }
}

/// A backup of one emulator's saves isn't put where another's are.
#[test]
fn a_restore_names_the_emulator_the_saves_were_made_with() {
    let h = madeup_home();
    back_up_now(&h, Kind::Manual);
    let index = archive::read_index(&newest(&h).path).unwrap();
    let saves = h.info().emu.unwrap().saves(&[]);
    let files: Vec<PathBuf> = index.files.iter().map(|f| f.rel.clone().into()).collect();
    assert!(saves.place(Path::new("/gone"), &files, &["MadeUp".into()]).is_ok());
    let why = saves.place(Path::new("/gone"), &files, &["PCSX2".into()]).unwrap_err();
    assert!(why.contains("made with PCSX2.") && why.contains("starts with MadeUp now"), "{why}");
}

/// A folder in the save with nothing in it may mean something to the game.
#[test]
fn empty_folders_in_a_save_come_back_too() {
    let h = madeup_home();
    let dir = h.home.join("MadeUp/SAVES/TEST12345DATA00");
    fs::create_dir_all(dir.join("slots/two")).unwrap();
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    fs::remove_dir_all(dir.join("slots")).unwrap();
    fs::create_dir_all(dir.join("other")).unwrap();
    // Nothing but them is another.
    assert!(restore_now(&h, b.clone()).unwrap().same);
    assert!(dir.join("slots/two").is_dir() && !dir.join("other").exists());
    fs::remove_dir_all(&dir).unwrap();
    write(&dir.join("since/a"), b"x");
    let undo = restore_now(&h, b).unwrap().undo.unwrap();
    assert!(dir.join("slots/two").is_dir() && !dir.join("since").exists());
    restore_now(&h, undo).unwrap();
    assert!(!dir.join("slots").exists() && read(&dir.join("since/a")) == "x");
}

/// What is there now can't be copied whole, or changes meanwhile: nothing is replaced.
#[test]
fn a_folder_that_cant_be_copied_first_isnt_replaced() {
    let h = madeup_home();
    let saves = h.home.join("MadeUp/SAVES");
    let own = saves.join("TEST12345DATA00/PARAM.SFO");
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    fs::write(&own, b"since").unwrap();
    let key = write(&saves.join("TEST12345SYS/a.rap"), b"key");
    let why = restore_now(&h, b.clone()).unwrap_err();
    assert!(why.contains("a.rap in it is a key or a licence") && why.contains("Nothing was changed"), "{why}");
    fs::remove_file(&key).unwrap();
    let link = saves.join("TEST12345SYS/link");
    std::os::unix::fs::symlink(&own, &link).unwrap();
    let why = restore_now(&h, b.clone()).unwrap_err();
    assert!(why.contains("link in it is a link"), "{why}");
    fs::remove_file(&link).unwrap();
    let new = saves.join("TEST12345DATA00/new");
    BEFORE_WRITING.set(Some(Box::new(move || drop(write(&new, b"x")))));
    let why = restore_now(&h, b.clone()).unwrap_err();
    BEFORE_WRITING.set(None);
    assert!(why.contains("changed just now"), "{why}");
    assert_eq!(read(&own), "since");
    restore_now(&h, b).unwrap();
    assert_eq!(read(&own), "save");
}

/// Made while the game writes, a backup would have some old and some new files.
#[test]
fn a_folder_that_changes_while_it_is_copied_makes_no_backup() {
    let h = madeup_home();
    let (dir, mut n) = (h.home.join("MadeUp/SAVES/TEST12345DATA00"), 0);
    BEFORE_WRITING.set(Some(Box::new(move || {
        n += 1;
        write(&dir.join(format!("new{n}")), b"x");
    })));
    let got = back_up_now(&h, Kind::Manual);
    BEFORE_WRITING.set(None);
    assert_eq!(got, Outcome::Failed("its save folder changed while it was copied".into()));
    assert!(store::list_game(&h.home.join("backups"), &h.info().game, &Default::default()).is_empty());
}

/// An earlier Lodestar knows no such folders and would put the files back one by one. It leaves a backup of a newer
/// format alone, so these have one, and no others do.
#[test]
fn an_earlier_lodestar_leaves_whole_folders_alone() {
    let (h, one) = (madeup_home(), quest());
    back_up_now(&h, Kind::Manual);
    back_up_now(&one, Kind::Manual);
    let index = |h: &Home| archive::read_index(&newest(h).path).unwrap();
    assert_eq!((index(&h).format, index(&one).format), (2, 1));
    let rels = index(&h).whole.into_iter().map(|w| w.rel).collect::<Vec<_>>();
    assert_eq!(rels, ["TEST12345DATA00", "TEST12345SYS"]);
    assert!(!newest(&h).newer);
}

/// A backup that names no folders to put back whole, or one that isn't the game's, is refused.
#[test]
fn a_whole_folder_the_backup_doesnt_name_right_is_refused() {
    let h = madeup_home();
    let saves = h.home.join("MadeUp/SAVES");
    let own = write(&saves.join("TEST12345DATA00/PARAM.SFO"), b"now");
    let plan = |files: &[&str]| archive::Plan {
        game: h.info().game,
        kind: Kind::Manual,
        created: 5,
        roots: vec![archive::RootIn {
            path: saves.clone(),
            portable: String::new(),
            files: files.iter().map(PathBuf::from).collect(),
        }],
        skipped: vec![],
    };
    let of = |name: &str, whole: &[&str]| {
        let whole = whole.iter().map(|w| archive::Whole { dir: saves.join(w), ..Default::default() }).collect();
        let about =
            archive::About { whole, cores: vec!["MadeUp".into()], console: "sony_psp".into(), ..Default::default() };
        let to = h.home.join("backups").join(name);
        archive::write_about(&to, &plan(&["TEST12345DATA00/PARAM.SFO"]), &about).unwrap();
        fs::write(&own, b"since").unwrap();
        let r = restore_now(&h, to);
        fs::write(&own, b"now").unwrap();
        r
    };
    assert!(of("a.zip", &[]).unwrap_err().contains("which of its folders belong together"));
    assert!(of("b.zip", &["TEST12345DATA00", "TEST54321DATA00"]).unwrap_err().contains("isn't one of the game's"));
    assert!(of("c.zip", &["TEST12345DATA00"]).is_ok());
}

/// Not sent to another PC, nor taken from one, also when there is no save here yet.
#[test]
fn whole_folders_arent_shared_with_other_pcs_yet() {
    use crate::saves::received::{No, gather};
    let h = madeup_home();
    assert_eq!(gather(&h.info(), &h.env(), None, &[], 1).err(), Some(No::NotYet));
    fs::remove_dir_all(h.home.join("MadeUp")).unwrap();
    assert_eq!(gather(&h.info(), &h.env(), None, &[], 1).err(), Some(No::NotYet));
}

/// A restore that was cut off left some of the old and some of the new: no backup of that.
#[test]
fn no_backup_is_made_of_a_folder_a_restore_left_half_done() {
    let h = madeup_home();
    let saves = h.home.join("MadeUp/SAVES");
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    fs::write(saves.join("TEST12345DATA00/PARAM.SFO"), b"since").unwrap();
    let journals = h.home.join("lodestar/data/save-backups");
    fs::create_dir_all(&journals).unwrap();
    assert!(!restore::unfinished_for(&journals, |_| true));
    restore::cut_off(&b, &h.home.join("backups"), &journals, &h.home);
    let its = |p: &Path| p.starts_with(saves.join("TEST12345DATA00"));
    assert!(restore::unfinished_for(&journals, its) && !restore::unfinished_for(&journals, |p| p.ends_with("other")));
}

/// The name of such a save can't be worked out: it goes back also where none is any more, and nowhere but there.
#[test]
fn a_save_told_by_part_of_its_name_comes_back_once_it_is_gone() {
    use crate::saves::received::{No, gather};
    let h = told_home();
    let files = h.home.join("MadeUp/files");
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    assert_eq!(archive::read_index(&b).unwrap().format, 1);
    fs::remove_file(files.join("QUEST-1A2B3C4D.eep")).unwrap();
    write(&files.join("RACER-5E6F7A8B.eep"), b"played on");
    restore_now(&h, b.clone()).unwrap();
    assert_eq!(read(&files.join("QUEST-1A2B3C4D.eep")), "save");
    assert_eq!(read(&files.join("RACER-5E6F7A8B.eep")), "played on");
    fs::remove_dir_all(h.home.join("MadeUp")).unwrap();
    restore_now(&h, b).unwrap();
    assert_eq!(read(&files.join("QUEST-1A2B3C4D.eep")), "save");
    assert_eq!(gather(&h.info(), &h.env(), None, &[], 1).err(), Some(No::NotYet));
}

/// A folder the player left out of such a save stays out, also where they added the save folder themselves: it is in no
/// backup, and one made before that doesn't bring it back.
#[test]
fn a_folder_left_out_of_a_whole_one_isnt_put_back() {
    let mut h = madeup_home();
    let saves = h.home.join("MadeUp/SAVES");
    let (own, out) = (saves.join("TEST12345DATA00/PARAM.SFO"), saves.join("TEST12345DATA00/out/a"));
    write(&out, b"save");
    back_up_now(&h, Kind::Manual);
    let b = newest(&h);
    assert_eq!(b.files, 4);
    h.off = vec![saves.join("TEST12345DATA00/out"), saves.join("TEST12345SYS")];
    for added in [vec![], vec![saves.clone()], vec![saves.join("TEST12345DATA00")]] {
        h.own = added;
        for f in [&own, &out, &saves.join("TEST12345SYS/a.iso")] {
            write(f, b"since");
        }
        restore_now(&h, b.path.clone()).unwrap();
        let now = [&own, &out, &saves.join("TEST12345SYS/a.iso")].map(|f| read(f));
        assert_eq!(now, ["save", "since", "since"], "added: {:?}", h.own);
    }
}

/// A save named after the game file and a sum nobody can work out may be another game's with a file of the same name:
/// then it goes into neither's backup, nor back over it. One named after something of the game's own is said to be both's.
#[test]
fn a_save_that_may_be_a_namesakes_is_no_ones() {
    use crate::saves::emu::{Saves, Told, Unplaced, saver};
    fn place(way: &saver::Way, out: &mut Saves) -> Result<(), Unplaced> {
        let dir = std::fs::canonicalize(way.reg.home.join("MadeUp/files")).unwrap();
        let name = way.e.rom.file_stem().unwrap().to_str().unwrap();
        let like = format!("{name}.{}.sav", "[0-9a-f]".repeat(8));
        out.told.push(Told::named(dir.clone(), &like, "MadeUp").unwrap().or_a_namesakes());
        out.told.push(Told::named(dir, "*-1A2B3C4D.eep", "MadeUp").unwrap());
        Ok(())
    }
    let mut h = told_home();
    saver::MADE_UP.set(saver::MADE_UP.get().map(|s| saver::Saver { place, ..s }));
    let files = h.home.join("MadeUp/files");
    let save = write(&files.join("Quest.0a1b2c3d.sav"), b"save");
    fs::remove_file(files.join("QUEST-1A2B3C4D.eep")).unwrap();
    back_up_now(&h, Kind::Manual);
    let b = newest(&h).path;
    let mut other = h.game.clone();
    (other.id, other.name) = (h.game.id + 1, "Quest DX".into());
    // Another game file's name, or another case: no namesake to this emulator.
    for (rom, alone) in [("other/Quest 2.iso", true), ("other/quest.iso", true), ("other/Quest.iso", false)] {
        other.emu.as_mut().unwrap().rom = write(&h.home.join("roms").join(rom), b"rom");
        h.alike = vec![other.clone()];
        fs::write(&save, b"played on").unwrap();
        let (seen, put) = (view(&h), restore_now(&h, b.clone()));
        assert_eq!((seen.folders.len(), seen.unplaced.is_none(), put.is_ok()), (alone.into(), alone, alone), "{rom}");
        assert_eq!(read(&save), if alone { "save" } else { "played on" }, "{rom}");
    }
    assert!(view(&h).unplaced.unwrap().line().contains("a game file of the same name"));
    // The player says which is its own.
    h.own = vec![save.clone()];
    assert_eq!(view(&h).folders.len(), 1);
    restore_now(&h, b).unwrap();
    assert_eq!(read(&save), "save");
    h.own.clear();
    write(&files.join("QUEST-1A2B3C4D.eep"), b"save");
    let said = view(&h).emulated;
    assert!(said.len() == 1 && said[0].contains("Quest DX"), "{said:?}");
}

/// A file, or a folder, of such a save that the player added themselves changes nothing: the save is backed up whole.
#[test]
fn a_file_of_a_whole_save_added_by_hand_is_no_other_save() {
    let mut h = madeup_home();
    let dir = h.home.join("MadeUp/SAVES/TEST12345DATA00");
    let own = write(&dir.join("Quest.sav"), b"save");
    for added in [own.clone(), dir.clone(), dir.parent().unwrap().to_path_buf()] {
        h.own = vec![added];
        fs::write(&own, format!("{:?}", h.own)).unwrap();
        assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)), "{:?}", h.own);
        let b = newest(&h);
        let index = archive::read_index(&b.path).unwrap();
        assert_eq!((b.files, index.roots.len(), index.whole.len()), (4, 1, 2), "{:?}", h.own);
        let was = read(&own);
        fs::write(&own, b"since").unwrap();
        restore_now(&h, b.path).unwrap();
        assert_eq!(read(&own), was);
    }
}

/// An emulator with users: the backup has each one's saves, and the question before a restore names those it changes.
#[test]
fn the_users_whose_saves_a_restore_changes_are_named() {
    use crate::emulation::detect::InstallKind;
    let mut h = home("sony_playstation4", "ps4/TEST12345/eboot.bin", &[]);
    h.install("shadps4", "shadPS4", InstallKind::Binary { path: h.home.join("bin/shadps4") });
    h.game.emu.as_mut().unwrap().rom.pop();
    h.game.source_id = "quest".into();
    let sfo = crate::scan::emulation::tests::sfo(&[("TITLE_ID", "TEST12345")]);
    write(&h.home.join("roms/ps4/TEST12345/sce_sys/param.sfo"), &sfo);
    let users = h.home.join(".local/share/shadPS4/home");
    // (It makes four from the start.)
    ["1000", "1001", "1002", "1003"].iter().for_each(|u| fs::create_dir_all(users.join(u)).unwrap());
    let save = |u: &str| write(&users.join(u).join("savedata/TEST12345/SLOT/a.bin"), b"save");
    let asked = |h: &Home, b: &Path, off: &[PathBuf]| {
        let mut game = h.info();
        game.off.extend_from_slice(off);
        let got = job(h, Job::Newer { game, backup: b.to_path_buf() });
        let found = got.into_iter().find_map(|d| if let Done::Newer { found, .. } = d { Some(found) } else { None });
        found.unwrap().emulated.into_iter().find(|l| l.contains("users"))
    };
    let one = save("1000");
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(..)));
    let b = newest(&h).path;
    fs::write(&one, b"since").unwrap();
    assert_eq!(asked(&h, &b, &[]), None, "one user plays it");
    let two = save("1001");
    assert!(asked(&h, &b, &[]).unwrap().ends_with("replaced: user 1000."), "the other's stay");
    fs::write(&one, b"save").unwrap();
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(..)));
    let b = newest(&h).path;
    let said = || asked(&h, &b, &[]);
    assert_eq!(said(), None);
    fs::write(&two, b"since").unwrap();
    assert!(said().unwrap().ends_with("replaced: user 1001."));
    assert_eq!(asked(&h, &b, &[users.join("1001")]), None, "left out");
    write(&one.with_file_name("b.bin"), b"new");
    assert!(said().unwrap().ends_with("replaced: user 1000, user 1001."));
    restore_now(&h, b.clone()).unwrap();
    assert_eq!((read(&one), read(&two), one.with_file_name("b.bin").exists()), ("save".into(), "save".into(), false));
    // Each backup says whose they are, the copy made before the restore too.
    let copy = store::list_game(&h.home.join("backups"), &h.info().game, &Default::default());
    let copy = copy.into_iter().find(|b| b.kind == Kind::BeforeRestore).unwrap().path;
    for made in [&b, &copy] {
        let whole = archive::read_index(made).unwrap().whole;
        assert_eq!(whole.iter().map(|w| w.who.as_str()).collect::<Vec<_>>(), ["user 1000", "user 1001"], "{made:?}");
    }
    // A user that is gone: refused, and nobody else's save is touched.
    fs::remove_dir_all(users.join("1001")).unwrap();
    fs::write(&one, b"since").unwrap();
    assert!(restore_now(&h, b).unwrap_err().contains("isn't in shadPS4 any more"));
    assert_eq!((read(&one), users.join("1001").exists()), ("since".into(), false));
}

/// Vita3K gives a new user the number of one that was deleted. The question before a restore names both.
#[test]
fn a_save_that_goes_to_another_user_is_said() {
    use crate::emulation::detect::InstallKind;
    let mut h = home("sony_vita", "vita/Quest.vpk", &[]);
    h.install("vita3k", "Vita3K", InstallKind::Binary { path: h.home.join("bin/Vita3K") });
    h.game.emu.as_mut().unwrap().serial = Some("TEST12345".into());
    h.game.source_id = "quest".into();
    let data = h.home.join(".local/share/Vita3K/Vita3K/ux0");
    let sfo = crate::scan::emulation::tests::sfo(&[("TITLE_ID", "TEST12345")]);
    write(&data.join("app/TEST12345/sce_sys/param.sfo"), &sfo);
    let user = data.join("user/00");
    let named = |n: &str| {
        write(&user.join("user.xml"), format!("<?xml version=\"1.0\"?><user id=\"00\" name=\"{n}\"/>").as_bytes())
    };
    let save = write(&user.join("savedata/TEST12345/data.bin"), b"save");
    let asked = |b: &Path, off: &[PathBuf]| {
        let mut game = h.info();
        game.off.extend_from_slice(off);
        let got = job(&h, Job::Newer { game, backup: b.to_path_buf() });
        let found = got.into_iter().find_map(|d| if let Done::Newer { found, .. } = d { Some(found) } else { None });
        found.unwrap().emulated.into_iter().filter(|l| l.contains("(user 00)")).collect::<Vec<_>>()
    };
    named("Eve");
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(..)));
    let b = newest(&h).path;
    assert!(asked(&b, &[]).is_empty(), "still hers");
    named("Adam");
    let said = asked(&b, &[]);
    assert!(said.len() == 1 && said[0].starts_with("The saves of Eve (user 00) in this backup go to Adam (user 00)"));
    assert!(asked(&b, &[user.join("savedata/TEST12345")]).is_empty(), "left out");
    // Also when the newest backups of several games go back.
    let several = |off: &[PathBuf]| {
        let mut game = h.info();
        game.off.extend_from_slice(off);
        let got = job(&h, Job::Offers { games: vec![game], backups: vec![b.clone()] });
        let found = got.into_iter().find_map(|d| if let Done::Offers { found, .. } = d { Some(found) } else { None });
        found.unwrap().into_iter().flat_map(|o| o.said).collect::<Vec<_>>()
    };
    assert_eq!(several(&[]), said);
    assert!(several(&[user.join("savedata/TEST12345")]).is_empty(), "left out");
    // One from before backups had the name.
    let root = data.join("user");
    let file = PathBuf::from("00/savedata/TEST12345/data.bin");
    let plan = archive::Plan {
        game: h.info().game,
        kind: Kind::Manual,
        created: 5,
        roots: vec![archive::RootIn { path: root, portable: String::new(), files: vec![file] }],
        skipped: vec![],
    };
    let whole = vec![archive::Whole { dir: user.join("savedata/TEST12345"), ..Default::default() }];
    let console = archive::read_index(&b).unwrap().console;
    let about = archive::About { whole, cores: vec!["Vita3K".into()], console, ..Default::default() };
    let old = h.home.join("backups/old.zip");
    archive::write_about(&old, &plan, &about).unwrap();
    let said = asked(&old, &[]);
    assert!(said.len() == 1 && said[0].starts_with("This backup doesn't say whose saves these were. They go to Adam"));
    // Said, not refused.
    for b in [b, old] {
        fs::write(&save, b"since").unwrap();
        restore_now(&h, b).unwrap();
        assert_eq!(read(&save), "save");
    }
}

/// Two copies of one game by different file names: their save is one, by the game's number.
#[test]
fn a_save_two_copies_of_a_game_share_is_said() {
    use crate::saves::emu::Alike;
    let mut h = home("sony_psp", "psp/Quest.iso", &[]);
    h.install("ppsspp", "PPSSPP", crate::emulation::detect::InstallKind::Binary { path: h.home.join("bin/PPSSPPSDL") });
    h.game.emu.as_mut().unwrap().serial = Some("TEST-12345".into());
    let mut other = h.game.clone();
    (other.id, other.name) = (h.game.id + 1, "Quest (translated)".into());
    other.emu.as_mut().unwrap().rom = write(&h.home.join("roms/psp/Quest T.iso"), b"rom");
    let games = [h.game.clone(), other];
    h.alike = Alike::of(&games).others(&h.game).iter().map(|g| (**g).clone()).collect();
    let save = write(&h.home.join(".config/ppsspp/PSP/SAVEDATA/TEST12345DATA00/a"), b"save");
    assert!(h.emu().shared_note(&[save]).unwrap().contains("Quest (translated)"));
}

/// A GameCube game in Dolphin; its folder for saves.
fn in_dolphin() -> (Home, PathBuf) {
    use crate::emulation::detect::InstallKind;
    let mut h = home("nintendo_gamecube", "gc/Quest.iso", &[]);
    h.install("dolphin", "Dolphin", InstallKind::Binary { path: h.home.join("bin/dolphin-emu") });
    h.game.emu.as_mut().unwrap().serial = Some("GTSE01".into());
    h.game.source_id = "quest".into();
    let dir = h.home.join(".local/share/dolphin-emu/GC/USA/Card A");
    (h, dir)
}

/// A save called `name` inside, with `text` in it.
fn gci(name: &str, text: &str) -> Vec<u8> {
    let mut head = [0u8; 0x40];
    head[..6].copy_from_slice(b"GTSE01");
    head[8..8 + name.len()].copy_from_slice(name.as_bytes());
    // (What comes after the name's end doesn't count.)
    head[0x27] = text.len() as u8;
    [&head[..], text.as_bytes()].concat()
}

fn asked(h: &Home, backup: PathBuf) -> Beside {
    let got = job(h, Job::Newer { game: h.info(), backup });
    got.into_iter().find_map(|d| if let Done::Newer { found, .. } = d { Some(found) } else { None }).expect("an answer")
}

#[test]
fn a_gamecube_save_isnt_left_in_two_files() {
    let (h, dir) = in_dolphin();
    let (then, now, other) = (dir.join("Finished.gci"), dir.join("01-GTSE-data.gci"), dir.join("01-GTSE-more.gci"));
    write(&then, &gci("data", "then"));
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let b = newest(&h).path;
    assert_eq!(asked(&h, b.clone()).emulated, Vec::<String>::new());
    // The game made it anew, under the name Dolphin gives it.
    fs::remove_file(&then).unwrap();
    write(&now, &gci("data", "now!!"));
    write(&other, &gci("more", "more"));
    for f in [&now, &other] {
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        fs::File::options().write(true).open(f).unwrap().set_modified(later).unwrap();
    }
    let q = asked(&h, b.clone());
    assert!(q.emulated.len() == 1 && q.emulated[0].contains("“01-GTSE-data.gci”"), "{:?}", q.emulated);
    assert_eq!(q.count, 1, "the other save stays, and is said");
    // Also when the newest backups of several games go back.
    let got = job(&h, Job::Offers { games: vec![h.info()], backups: vec![b.clone()] });
    let found = got.into_iter().find_map(|d| if let Done::Offers { found, .. } = d { Some(found) } else { None });
    assert_eq!(found.unwrap().remove(0).said, q.emulated);
    let r = restore_now(&h, b.clone()).unwrap();
    assert_eq!((r.put_away, r.whole, r.unsure), (1, false, vec![]));
    assert_eq!(fs::read(&then).unwrap(), gci("data", "then"));
    assert!(!now.exists() && other.exists());
    // And back again.
    restore_now(&h, r.undo.unwrap()).unwrap();
    assert_eq!(fs::read(&now).unwrap(), gci("data", "now!!"));
    assert!(!then.exists() && other.exists());
}

/// Dolphin's folder has every game's saves, a file each: a restore is of one game's only.
#[test]
fn other_games_gamecube_saves_in_the_folder_stay() {
    let (h, dir) = in_dolphin();
    let racer = |text: &str| [b"GOTE52", &gci("racer", text)[6..]].concat();
    let (quest, other) = (dir.join("01-GTSE-data.gci"), dir.join("52-GOTE-racer.gci"));
    write(&quest, &gci("data", "then"));
    write(&other, &racer("then"));
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let b = newest(&h).path;
    let index = archive::Reader::open(&b).unwrap().index().unwrap();
    assert_eq!(index.files.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>(), ["01-GTSE-data.gci"]);
    write(&quest, &gci("data", "since"));
    write(&other, &racer("since"));
    let new = write(&dir.join("52-GOTE-more.gci"), &racer("new"));
    restore_now(&h, b).unwrap();
    assert_eq!(fs::read(&quest).unwrap(), gci("data", "then"));
    assert_eq!((fs::read(&other).unwrap(), fs::read(&new).unwrap()), (racer("since"), racer("new")));
}

#[test]
fn a_gamecube_save_left_out_stays_in_its_file() {
    let (mut h, dir) = in_dolphin();
    let (then, now) = (dir.join("Finished.gci"), dir.join("01-GTSE-data.gci"));
    // Both in the backup: both come back.
    write(&then, &gci("data", "then"));
    write(&now, &gci("data", "then too"));
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let both = newest(&h).path;
    write(&then, &gci("data", "since"));
    assert_eq!(restore_now(&h, both).unwrap().put_away, 0);
    assert_eq!((fs::read(&then).unwrap(), fs::read(&now).unwrap()), (gci("data", "then"), gci("data", "then too")));
    // The player left out the one that is here.
    fs::remove_file(&now).unwrap();
    write(&then, &gci("data", "alone"));
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let one = newest(&h).path;
    write(&now, &gci("data", "mine"));
    h.off = vec![now.clone()];
    write(&then, &gci("data", "since"));
    let r = restore_now(&h, one.clone()).unwrap();
    assert_eq!(r.put_away, 0);
    assert!(r.unsure.len() == 1 && r.unsure[0].starts_with("“01-GTSE-data.gci” holds a save"), "{:?}", r.unsure);
    assert_eq!(asked(&h, one.clone()).emulated, r.unsure);
    assert_eq!(fs::read(&now).unwrap(), gci("data", "mine"));
    // … or the one in the backup: nothing comes for the one here.
    h.off = vec![then];
    let _ = restore_now(&h, one);
    assert_eq!(fs::read(&now).unwrap(), gci("data", "mine"));
}

#[test]
fn a_playstation_card_of_another_name_is_said() {
    use crate::emulation::detect::InstallKind;
    use crate::saves::emu::ps1card::tests::card;
    let mut h = home("sony_playstation", "psx/Quest (USA).chd", &[]);
    h.install("duckstation", "DuckStation", InstallKind::Binary { path: h.home.join("bin/duckstation-qt") });
    h.game.emu.as_mut().unwrap().serial = Some("SLUS-12345".into());
    h.game.source_id = "quest".into();
    let dir = h.home.join(".local/share/duckstation/memcards");
    let (then, now) = (dir.join("Quest (USA)_1.mcd"), dir.join("My Quest_1.mcd"));
    write(&then, &card(&["BASLUS-12345QUEST"]));
    // (Another game's.)
    write(&dir.join("Racer_1.mcd"), &card(&["BASLUS-54321RACER"]));
    assert!(matches!(back_up_now(&h, Kind::Manual), Outcome::Made(_)));
    let b = newest(&h).path;
    assert_eq!(asked(&h, b.clone()).emulated, Vec::<String>::new());
    fs::remove_file(&then).unwrap();
    write(&now, &card(&["BASLUS-12345QUEST", "BASLUS-12345QUEST2"]));
    let said = asked(&h, b.clone()).emulated;
    assert!(said.len() == 1 && said[0].contains("“Quest (USA)_1.mcd”, and there is also “My Quest_1.mcd”"), "{said:?}");
    let r = restore_now(&h, b.clone()).unwrap();
    assert_eq!((r.put_away, then.exists()), (0, true));
    assert_eq!(r.unsure, said, "the result says so too");
    // The restored one may be the newer one by its time.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::File::options().write(true).open(&now).unwrap().set_modified(old).unwrap();
    assert_eq!(asked(&h, b.clone()).emulated, said);
    let r = restore_now(&h, b.clone()).unwrap();
    assert!(r.same && r.unsure == said, "{r:?}");
    h.off = vec![now.clone()];
    assert_eq!(asked(&h, b).emulated, Vec::<String>::new(), "an older one the player left out");
    assert_eq!(fs::read(&now).unwrap(), card(&["BASLUS-12345QUEST", "BASLUS-12345QUEST2"]), "the one here stays");
}
