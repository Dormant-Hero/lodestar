//! A backup's folders that this computer doesn't know as the game's: the question before a restore
//! names them, and with the player's yes they are the game's here too. Made-up games in a test home.

use super::restore_tests::{World, prefix, put, world};
use super::tests::settle;
use super::*;
use crate::model::{LaunchSpec, ScannedGame};
use crate::saves::{archive, store};
use std::fs;

const ODD: &str = "drive_c/users/player/Documents/Odd Place";

/// Two games in one Wine prefix: "Made-up Valley" (in the list) and "Pretend Hills" (not in it).
fn two_games(w: &mut World, prefix: &Path) -> [GameId; 2] {
    games(w, prefix, [("valley.desktop", "Made-up Valley"), ("hills.desktop", "Pretend Hills")])
}

fn games(w: &mut World, prefix: &Path, of_them: [(&str, &str); 2]) -> [GameId; 2] {
    let of = |id: &str, name: &str| {
        let mut g = ScannedGame::new(Source::Desktop, id, name);
        g.launch = Some(LaunchSpec::Command {
            program: "wine".into(),
            args: vec!["game.exe".into()],
            cwd: None,
            env: vec![("WINEPREFIX".into(), prefix.to_string_lossy().into_owned())],
        });
        g
    };
    let games = of_them.map(|(id, name)| of(id, name));
    crate::db::Db::open(&w.st.paths.db_file()).unwrap().merge_scan(&games, &[Source::Desktop]).unwrap();
    w.st.reload_library();
    of_them.map(|(_, n)| w.st.library.games.iter().find(|g| g.name == n).unwrap().id)
}

/// The question before a restore of `b` is open: what it says of folders it doesn't know.
fn asked(w: &mut World, id: GameId, b: &Path) -> Option<String> {
    w.st.saves.newer = None;
    w.st.count_newer(id, b);
    assert!(w.st.restore_looks(), "Restore waits until the question says it all");
    settle(&mut w.st);
    assert!(!w.st.restore_looks());
    w.st.offers_note(id, b)
}

/// As a backup by a Lodestar that didn't note whose folder it is.
fn made_before(w: &World, b: &Path, when: i64) -> PathBuf {
    let idx = archive::read_index(b).unwrap();
    let roots = idx.roots.iter().enumerate().map(|(n, r)| archive::RootIn {
        path: r.path.clone().into(),
        portable: r.portable.clone(),
        files: idx.files.iter().filter(|f| f.root == n).map(|f| f.rel.clone().into()).collect(),
    });
    let roots = roots.collect();
    let plan = archive::Plan { game: idx.game.clone(), kind: Kind::Manual, created: when, roots, skipped: vec![] };
    let path = store::new_path(&store::game_dir(w.st.config.save_backups.folder.as_ref().unwrap(), &idx.game), when);
    archive::write(&path, &plan).unwrap();
    path
}

/// "Pretend Hills" with a folder the player added in a shared prefix, backed up on the old computer: with
/// a note of that, and as an earlier Lodestar did it. Then the new computer: another prefix, no settings.
fn new_computer() -> (World, [GameId; 2], [PathBuf; 2], PathBuf) {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/new"));
    prefix(&old, "player");
    prefix(&new, "player");
    let [_, id] = two_games(&mut w, &old);
    put(&old.join(ODD).join("slot.sav"), b"first");
    w.st.add_own_save_folder(id, old.join(ODD));
    settle(&mut w.st);
    w.back_up(id, Kind::Manual);
    let noted = w.st.latest_backup(id).unwrap().path;
    let idx = archive::read_index(&noted).unwrap();
    assert_eq!(idx.roots.iter().map(|r| r.added).collect::<Vec<_>>(), [archive::Added::Folder]);
    let before = made_before(&w, &noted, 1_000);
    assert!(!String::from_utf8_lossy(&fs::read(&before).unwrap()).contains("\"added\""));
    w.st.config.save_backups.own.clear();
    fs::remove_dir_all(&old).unwrap();
    let ids = two_games(&mut w, &new);
    (w, ids, [noted, before], new.join(ODD))
}

/// What was reported: on a new computer nothing knows the folder. The question names it and where it
/// goes; Restore puts the saves there and adds the folder to the game's.
#[test]
fn a_folder_the_player_added_goes_back_on_a_new_computer() {
    for (n, words) in ["a save folder you added yourself", "Lodestar doesn't know"].into_iter().enumerate() {
        let (mut w, [other, id], backups, to) = new_computer();
        let b = backups[n].clone();
        // Without the question: refused, saying what to do.
        let why = w.restore(id, b.clone()).unwrap_err();
        assert!(why.contains("isn't one of the game's save folders") && why.contains("Add folder…"), "{why}");
        assert!(!to.exists());
        let says = asked(&mut w, id, &b).expect("named in the question");
        assert!(
            says.contains(words) && says.contains("~/Games/new/drive_c/users/player/Documents/Odd Place"),
            "{says}"
        );
        w.restore(id, b.clone()).unwrap();
        settle(&mut w.st);
        assert_eq!(fs::read(to.join("slot.sav")).unwrap(), b"first");
        assert_eq!(w.st.own_save_folders(id), std::slice::from_ref(&to));
        assert!(w.st.own_save_folders(other).is_empty());
        // Known from now on: nothing to ask.
        put(&to.join("slot.sav"), b"second");
        assert_eq!(asked(&mut w, id, &b), None);
        w.restore(id, b).unwrap();
        assert_eq!(fs::read(to.join("slot.sav")).unwrap(), b"first");
        assert_eq!(w.st.own_save_folders(id).len(), 1);
    }
}

/// In the game's own install folder a restore may write anyway. The question names the folder there too,
/// and it is the game's from then on: else nothing would back up the saves made there since.
#[test]
fn an_added_folder_in_the_games_own_folder_is_added_again() {
    let mut w = world(&[]);
    let install = |w: &mut World, name: &str| {
        let dir = w.home.join("Games").join(name);
        put(&dir.join("game.bin"), b"game");
        let mut g = ScannedGame::new(Source::Desktop, "hills.desktop", "Pretend Hills");
        g.install_dir = Some(dir.clone());
        crate::db::Db::open(&w.st.paths.db_file()).unwrap().merge_scan(&[g], &[Source::Desktop]).unwrap();
        w.st.reload_library();
        (w.st.library.games[0].id, dir.join("odd place"))
    };
    let (id, old) = install(&mut w, "Hills");
    put(&old.join("slot.sav"), b"first");
    w.st.add_own_save_folder(id, old.clone());
    settle(&mut w.st);
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap().path;
    assert_eq!(asked(&mut w, id, &b), None, "it is the game's here");
    let before = made_before(&w, &b, 1_000);
    w.st.config.save_backups.own.clear();
    fs::remove_dir_all(w.home.join("Games/Hills")).unwrap();
    let (id, new) = install(&mut w, "Hills Again");

    // (An earlier Lodestar's backup doesn't say whose the folder is.)
    let says = asked(&mut w, id, &before).expect("named in the question");
    assert!(says.contains("Lodestar doesn't know") && says.contains("~/Games/Hills Again/odd place"), "{says}");
    let says = asked(&mut w, id, &b).expect("named in the question");
    assert!(
        says.contains("a save folder you added yourself") && says.contains("~/Games/Hills Again/odd place"),
        "{says}"
    );
    w.restore(id, b.clone()).unwrap();
    settle(&mut w.st);
    assert_eq!(fs::read(new.join("slot.sav")).unwrap(), b"first");
    assert_eq!(w.st.own_save_folders(id), std::slice::from_ref(&new));
    put(&new.join("slot.sav"), b"played on");
    w.back_up(id, Kind::AfterPlay);
    let newest = w.st.latest_backup(id).unwrap().path;
    assert_ne!(newest, b, "what is played since is backed up");
    assert_eq!(asked(&mut w, id, &b), None, "known from now on");
}

/// The yes is for the backup the question was about, and gone with a no.
#[test]
fn a_yes_is_for_its_own_question() {
    let (mut w, [_, id], [noted, before], to) = new_computer();
    assert!(asked(&mut w, id, &noted).is_some());
    w.restore(id, before).unwrap_err();
    assert!(asked(&mut w, id, &noted).is_some());
    w.st.saves.newer = None;
    w.restore(id, noted).unwrap_err();
    assert!(!to.exists() && w.st.own_save_folders(id).is_empty());
}

/// A folder left out stays so, and isn't asked about; one of another game's neither.
#[test]
fn a_folder_left_out_or_anothers_is_not_asked_about() {
    let (mut w, [other, id], [noted, _], to) = new_computer();
    w.st.leave_out_save_folder(id, to.clone());
    settle(&mut w.st);
    assert_eq!(asked(&mut w, id, &noted), None);
    let _ = w.restore(id, noted.clone());
    assert!(!to.exists());
    w.st.config.save_backups.off.clear();
    for p in [to.clone(), to.parent().unwrap().join("Odd Place/inside")] {
        w.st.config.save_backups.own.clear();
        w.st.add_own_save_folder(other, p);
        settle(&mut w.st);
        assert_eq!(asked(&mut w, id, &noted), None);
        w.restore(id, noted.clone()).unwrap_err();
        assert!(!to.exists());
    }
}

/// "Restore latest" of several games: the question names each game with such a folder.
#[test]
fn restore_latest_names_the_games_with_such_folders() {
    let (mut w, [other, id], _, to) = new_computer();
    let slot = w.home.join("Games/new/drive_c/users/player/AppData/Roaming/MadeUpValley/slot.sav");
    put(&slot, b"valley");
    w.back_up(other, Kind::Manual);
    put(&slot, b"later");
    let ids = [other, id];
    // Not asked: that game is left as it is, the other goes back.
    w.st.restore_latest(&ids);
    settle(&mut w.st);
    assert!(!to.exists());
    assert_eq!(fs::read(&slot).unwrap(), b"valley");
    w.st.look_for_offers(&ids);
    assert!(w.st.restore_looks());
    settle(&mut w.st);
    let says = w.st.offers_notes().unwrap();
    assert!(says.starts_with("Pretend Hills: This backup has a save folder you added yourself."), "{says}");
    assert!(!says.contains("Made-up Valley"), "{says}");
    // What is said of an emulator's users, too.
    let found = w.st.saves.offers.as_mut().unwrap().found.as_mut().unwrap();
    found[0].users = vec!["Eve's go to Adam.".into()];
    let more = w.st.offers_notes().unwrap();
    assert_eq!(more, format!("{says}\n\nPretend Hills: Eve's go to Adam."));
    w.st.restore_latest(&ids);
    settle(&mut w.st);
    assert_eq!(fs::read(to.join("slot.sav")).unwrap(), b"first");
    assert_eq!(w.st.own_save_folders(id), [to]);
}

/// The question about several games stays open for many frames: what it says is worked out again only when
/// there is something new.
#[test]
fn the_question_about_several_games_is_worked_out_once() {
    let (mut w, [other, id], _, _) = new_computer();
    let ids = [other, id];
    let first = w.st.latest_notes(&ids);
    assert!(std::sync::Arc::ptr_eq(&first, &w.st.latest_notes(&ids)), "nothing new");
    assert!(!first.notes.iter().any(|n| n.contains("Odd Place")));
    settle(&mut w.st);
    let found = w.st.latest_notes(&ids);
    assert!(found.notes.iter().any(|n| n.contains("Odd Place")), "{found:?}");
    assert!(std::sync::Arc::ptr_eq(&found, &w.st.latest_notes(&ids)));
    assert_eq!(*found, w.st.latest_notes_now(&ids));
    // The backups were listed again; other games; asked anew.
    w.st.name_backups();
    assert!(!std::sync::Arc::ptr_eq(&found, &w.st.latest_notes(&ids)));
    assert!(w.st.latest_notes(&[other]).notes.is_empty());
    w.st.forget_offers();
    assert!(!w.st.latest_notes(&ids).notes.iter().any(|n| n.contains("Odd Place")), "looked for again first");
}

/// Backups of a game that isn't in the library, given to the wrong one with the folder the player had added:
/// taking them back takes the folder back too, so the right one gets both. One the player adds to that game
/// themself, before or after, stays its own.
#[test]
fn a_wrong_pick_gives_the_added_folder_back() {
    for its_own in [None, Some("before"), Some("after")] {
        let (mut w, _, [backup, _], to) = new_computer();
        let new = w.home.join("Games/new");
        let [wrong, right] =
            games(&mut w, &new, [("valley.desktop", "Made-up Valley"), ("far.desktop", "Distant Hills")]);
        settle(&mut w.st);
        if its_own == Some("before") {
            fs::create_dir_all(&to).unwrap();
            w.st.add_own_save_folder(wrong, to.clone());
            settle(&mut w.st);
        }
        let give = |w: &mut World, id| {
            let says = asked(w, id, &backup);
            w.st.restore_to(id, backup.clone());
            settle(&mut w.st);
            (says.is_some(), w.st.saves.restored.clone().unwrap().1)
        };
        let (named, went) = give(&mut w, wrong);
        went.unwrap();
        assert_eq!(named, its_own != Some("before"));
        assert_eq!(w.st.own_save_folders(wrong), std::slice::from_ref(&to));
        if its_own == Some("after") {
            w.st.add_own_save_folder(wrong, to.clone());
        }
        let key = w.st.given_to(wrong)[0].0.clone();
        w.st.take_back(&key);
        settle(&mut w.st);
        assert!(to.join("slot.sav").exists(), "no save is changed");
        if its_own.is_some() {
            assert_eq!(w.st.own_save_folders(wrong), std::slice::from_ref(&to), "{its_own:?}");
            continue;
        }
        assert!(w.st.own_save_folders(wrong).is_empty());
        let (named, went) = give(&mut w, right);
        assert!(named, "asked about for this one too");
        went.unwrap();
        assert_eq!(w.st.own_save_folders(right), std::slice::from_ref(&to));
    }
}

/// A pick whose restore is refused gives the game nothing: its own backup stays its latest.
#[test]
fn a_pick_that_is_refused_is_not_kept() {
    let (mut w, _, [backup, _], _) = new_computer();
    let new = w.home.join("Games/new");
    let [id, _] = games(&mut w, &new, [("valley.desktop", "Made-up Valley"), ("far.desktop", "Distant Hills")]);
    settle(&mut w.st);
    put(&new.join("drive_c/users/player/AppData/Roaming/MadeUpValley/slot.sav"), b"valley");
    w.back_up(id, Kind::Manual);
    // (The other game's is newer than its own.)
    let own = w.st.latest_backup(id).unwrap().path;
    let older = made_before(&w, &own, 500);
    fs::remove_file(&own).unwrap();
    w.st.count_saves();
    settle(&mut w.st);
    assert_eq!(w.st.latest_backup(id).unwrap().path, older);
    // (Nothing asked about its folder.)
    w.st.saves.newer = None;
    w.st.restore_to(id, backup.clone());
    settle(&mut w.st);
    assert!(matches!(&w.st.saves.restored, Some((i, Err(_))) if *i == id), "{:?}", w.st.saves.restored);
    assert!(w.st.config.save_backups.given.is_empty() && w.st.given_to(id).is_empty());
    assert_eq!(w.st.latest_backup(id).unwrap().path, older);
    assert!(w.st.backed_up_games().iter().any(|e| e.id.is_none() && e.backups.iter().any(|b| b.path == backup)));
}

/// A save file the player picked by itself goes back the same way, and only that file is added.
#[test]
fn a_file_the_player_added_goes_back() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/new"));
    prefix(&old, "player");
    prefix(&new, "player");
    let [_, id] = two_games(&mut w, &old);
    let file = "drive_c/users/player/Documents/hills.sav";
    put(&old.join(file), b"first");
    w.st.add_own_save_folder(id, old.join(file));
    settle(&mut w.st);
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap().path;
    assert_eq!(archive::read_index(&b).unwrap().roots[0].added, archive::Added::Files);
    w.st.config.save_backups.own.clear();
    let [_, id] = two_games(&mut w, &new);
    let says = asked(&mut w, id, &b).unwrap();
    assert!(says.contains("save files you added yourself") && says.contains("Documents/hills.sav"), "{says}");
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(new.join(file)).unwrap(), b"first");
    assert_eq!(w.st.own_save_folders(id), [new.join(file)]);
}

/// A backup that names a folder in a Wine prefix in the home folder no game here uses: it goes to the same
/// place in the prefix the game has now, never into that one, and the question says where.
#[test]
fn a_folder_in_an_unknown_prefix_goes_to_the_games_own() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (p, unknown) = (w.home.join("Games/new"), w.home.join("Games/other"));
    prefix(&p, "player");
    prefix(&unknown, "player");
    let [_, id] = two_games(&mut w, &p);
    let game = w.st.game_info(w.st.library.get(id).unwrap()).game;
    let root = unknown.join(ODD);
    put(&root.join("slot.sav"), b"first");
    let plan = archive::Plan {
        game: game.clone(),
        kind: Kind::Manual,
        created: 1_000,
        roots: vec![archive::RootIn {
            path: root.clone(),
            portable: format!("<home>/Games/other/{ODD}"),
            files: vec!["slot.sav".into()],
        }],
        skipped: vec![],
    };
    let b = store::new_path(&store::game_dir(w.st.config.save_backups.folder.as_ref().unwrap(), &game), 1_000);
    archive::write(&b, &plan).unwrap();
    put(&root.join("slot.sav"), b"another's");
    let says = asked(&mut w, id, &b).unwrap();
    assert!(says.contains("~/Games/new/drive_c/users/player/Documents/Odd Place"), "{says}");
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(p.join(ODD).join("slot.sav")).unwrap(), b"first");
    assert_eq!(fs::read(root.join("slot.sav")).unwrap(), b"another's");
    assert_eq!(w.st.own_save_folders(id), [p.join(ODD)]);
}

/// A backup from anywhere, naming places no save folder is: never asked about, never written to, also
/// when the yes is made up.
#[test]
fn a_crafted_backup_is_refused() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let p = w.home.join("Games/new");
    prefix(&p, "player");
    let [other, id] = two_games(&mut w, &p);
    let folder = w.st.config.save_backups.folder.clone().unwrap();
    let game = w.st.game_info(w.st.library.get(id).unwrap()).game;
    let user = "<prefix>/drive_c/users/player";
    let bad = [
        "/etc/made-up".to_string(),
        "<home>/.config/autostart".into(),
        "<home>/.config/autostart/deeper".into(),
        "<home>/.config/systemd/user".into(),
        "<home>/.config".into(),
        "<home>/.local/bin".into(),
        "<home>/.local/share/applications".into(),
        "<home>/.local/share/lodestar".into(),
        "<home>/.ssh".into(),
        "<home>/.bashrc.d".into(),
        "<home>/bin/tools".into(),
        "<home>/Desktop/things".into(),
        "<home>/Documents".into(),
        "<home>/Games/../.ssh/keys".into(),
        "<prefix>/drive_c/windows/system32".into(),
        "<prefix>/drive_c/Windows/System32".into(),
        "<prefix>/drive_c".into(),
        "<prefix>/dosdevices".into(),
        "<prefix>/drive_c/users".into(),
        user.into(),
        format!("{user}/Documents"),
        format!("{user}/AppData/Roaming"),
        format!("{user}/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Startup"),
        format!("{user}/Start Menu/Programs/Startup"),
        format!("{user}/Desktop/Odd Place"),
        format!("{user}/AppData/Roaming/MadeUpValley"),
        format!("{user}/Documents/Made-up Valley"),
        "<prefix>/drive_c/Program Files/Common Files/Odd".into(),
        "<prefix>/drive_c/ProgramData".into(),
        "<home>/go/bin".into(),
        // Another game's folder but for capitals, and whole prefixes.
        format!("{user}/Documents/its PLACE"),
        "<home>/Games/another pfx".into(),
        "<home>/Prefixes/all".into(),
        // (These by the files.)
        "<home>/Prefixes/brought".into(),
        format!("{user}/Odd Place"),
    ];
    let file = |portable: &str| match portable {
        "<home>/Prefixes/brought" => "drive_c/users/player/Documents/slot.sav",
        "<prefix>/drive_c/users/player/Odd Place" => "Start Menu/Programs/Startup/slot.sav",
        _ => "slot.sav",
    };
    w.st.add_own_save_folder(other, p.join("drive_c/users/player/Documents/Its place"));
    for d in ["Games/another pfx/drive_c", "Prefixes/all/one/pfx/drive_c"] {
        fs::create_dir_all(w.home.join(d)).unwrap();
    }
    let mut named: Vec<&String> = vec![];
    for (n, portable) in bad.iter().enumerate() {
        // (A path that fits the name, as in a real backup: else the name says nothing.)
        let below = portable.split_once(">/").map_or("etc", |(_, rel)| rel);
        let source = w.home.join(format!("made/{n}")).join(below);
        put(&source.join(file(portable)), b"planted");
        let now = [("<home>", &w.home), ("<prefix>", &p)];
        let at = now.iter().find_map(|(name, d)| Some(d.join(portable.strip_prefix(*name)?.trim_start_matches('/'))));
        let at = at.unwrap_or_else(|| portable.into());
        // The zip names the forbidden place as its folder's; `added` says the player chose it.
        for added in [archive::Added::No, archive::Added::Folder] {
            let when = 1_000 + 2 * n as i64 + i64::from(added == archive::Added::Folder);
            let roots = vec![archive::RootIn {
                path: source.clone(),
                portable: portable.clone(),
                files: vec![file(portable).into()],
            }];
            let plan = archive::Plan { game: game.clone(), kind: Kind::Manual, created: when, roots, skipped: vec![] };
            let b = store::new_path(&store::game_dir(&folder, &game), when);
            let about = archive::About { added: vec![(source.clone(), added)], ..Default::default() };
            archive::write_about(&b, &plan, &about).unwrap();
            if asked(&mut w, id, &b).is_some() {
                named.push(portable);
                continue;
            }
            let offer = Offer { at: vec![at.clone()], added: true, files: false };
            w.st.saves.newer.as_mut().unwrap().2.as_mut().unwrap().offers = vec![offer];
            w.restore(id, b).unwrap_err();
            settle(&mut w.st);
            assert!(!at.join(file(portable)).exists(), "{portable}");
            assert!(w.st.own_save_folders(id).is_empty(), "{portable}");
        }
    }
    assert!(named.is_empty(), "asked about: {named:#?}");
}

/// A folder right in the home folder that the player added for a Windows game, whatever its name: it goes back there
/// with a yes, and never into the prefix's Documents, where the game wouldn't look.
#[test]
fn an_added_folder_in_the_home_folder_never_goes_to_the_prefix() {
    for folder in ["Saves/Hills", "Documents/Hills saves", "Dokumente/Hills saves"] {
        for made in [true, false] {
            let case = format!("{folder}, prefix made {made}");
            let mut w = world(&["<winDocuments>/Valley"]);
            let (old, new, own) = (w.home.join("Games/old"), w.home.join("Games/new"), w.home.join(folder));
            prefix(&old, "player");
            let [_, id] = two_games(&mut w, &old);
            put(&own.join("slot.sav"), b"first");
            w.st.add_own_save_folder(id, own.clone());
            settle(&mut w.st);
            w.back_up(id, Kind::Manual);
            let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
            w.st.config.save_backups.own.clear();
            fs::remove_dir_all(&old).unwrap();
            fs::remove_dir_all(own.parent().unwrap()).unwrap();
            if made {
                prefix(&new, "player");
            }
            let [_, id] = two_games(&mut w, &new);
            let why = w.restore(id, b.clone()).unwrap_err();
            // (What was in Documents may be the prefix's: that shows once it is made.)
            if !made && folder.starts_with("Documents") {
                assert!(why.contains("Start the game once"), "{case}: {why}");
                assert_eq!(asked(&mut w, id, &b), None, "{case}");
                prefix(&new, "player");
            } else {
                assert!(why.contains("Add folder…"), "{case}: {why}");
            }
            let says = asked(&mut w, id, &b).unwrap_or_else(|| panic!("{case}: not named in the question"));
            assert!(says.contains(&format!("~/{folder}")) && !says.contains("drive_c"), "{case}: {says}");
            w.restore(id, b).unwrap_or_else(|why| panic!("{case}: {why}"));
            settle(&mut w.st);
            assert_eq!(fs::read(own.join("slot.sav")).unwrap(), b"first", "{case}");
            assert_eq!(w.st.own_save_folders(id), std::slice::from_ref(&own), "{case}");
        }
    }
}

/// A folder in the home folder's Documents that the player added, where the list has the game's saves in the prefix's
/// Documents (a link to them on the old computer): it goes to the new prefix's own.
#[test]
fn an_added_folder_that_the_list_has_in_documents_goes_to_the_prefixs() {
    let mut w = world(&["<winDocuments>/Valley"]);
    let (old, new) = (w.home.join("Games/old"), w.home.join("Games/new"));
    prefix(&old, "player");
    let [id, _] = two_games(&mut w, &old);
    let own = w.home.join("Documents/Valley");
    put(&own.join("slot.sav"), b"first");
    w.st.add_own_save_folder(id, own.clone());
    settle(&mut w.st);
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap().path;
    assert_eq!(archive::read_index(&b).unwrap().roots[0].added, archive::Added::Folder);
    w.st.config.save_backups.own.clear();
    fs::remove_dir_all(&old).unwrap();
    fs::remove_dir_all(&own).unwrap();
    prefix(&new, "player");
    let [id, _] = two_games(&mut w, &new);
    w.restore(id, b).unwrap();
    let to = new.join("drive_c/users/player/Documents/Valley/slot.sav");
    assert_eq!(fs::read(to).unwrap(), b"first");
    assert!(!own.exists());
}
