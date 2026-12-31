//! Restoring a game's saves where the game keeps them now: another Wine prefix, install folder or
//! Windows user name than when they were backed up. Made-up games in a test home.

use super::tests::settle;
use super::*;
use crate::model::{LaunchSpec, ScannedGame};
use crate::saves::manifest::{Data, Entry, FileEntry, When};
use std::fs;

pub(super) struct World {
    _dir: tempfile::TempDir,
    pub st: AppState,
    pub home: PathBuf,
}

pub(super) fn put(p: &Path, b: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, b).unwrap();
}

/// A Wine prefix with the user `user`, as Wine makes one.
pub(super) fn prefix(p: &Path, user: &str) {
    let u = p.join("drive_c/users").join(user);
    for d in ["AppData/Roaming", "AppData/Local", "AppData/LocalLow", "Documents"] {
        fs::create_dir_all(u.join(d)).unwrap();
    }
    fs::create_dir_all(p.join("drive_c/users/Public")).unwrap();
}

/// A library with save backups on and a save-location list naming `paths` for "Made-up Valley".
pub(super) fn world(paths: &[&str]) -> World {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.config.save_backups.enabled = true;
    st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
    let data = Data {
        games: vec![Entry {
            name: "Made-up Valley".into(),
            files: paths
                .iter()
                .map(|p| FileEntry {
                    path: p.to_string(),
                    tags: vec!["save".into()],
                    when: vec![When { os: Some("windows".into()), store: None }],
                })
                .collect(),
            ..Default::default()
        }],
        ..Default::default()
    };
    put(&st.paths.cache_dir.join("save-backups/manifest.json"), &serde_json::to_vec(&data).unwrap());
    let home = st.paths.home.clone();
    World { _dir: dir, st, home }
}

impl World {
    /// "Made-up Valley" as the library has it now: started in `prefix`, installed in `install`.
    pub fn game(&mut self, prefix: &Path, install: Option<&Path>) -> GameId {
        let mut g = ScannedGame::new(Source::Desktop, "valley.desktop", "Made-up Valley");
        g.install_dir = install.map(Path::to_path_buf);
        g.launch = Some(LaunchSpec::Command {
            program: "wine".into(),
            args: vec!["valley.exe".into()],
            cwd: None,
            env: vec![("WINEPREFIX".into(), prefix.to_string_lossy().into_owned())],
        });
        let mut db = crate::db::Db::open(&self.st.paths.db_file()).unwrap();
        db.merge_scan(&[g], &[Source::Desktop]).unwrap();
        self.st.reload_library();
        self.st.library.games.iter().find(|g| g.name == "Made-up Valley").unwrap().id
    }

    pub fn back_up(&mut self, id: GameId, kind: Kind) {
        self.st.back_up_as(&[id], kind, true);
        settle(&mut self.st);
        self.st.count_saves();
        settle(&mut self.st);
    }

    pub fn restore(&mut self, id: GameId, backup: PathBuf) -> Result<String, String> {
        self.st.restore_saves(id, backup);
        settle(&mut self.st);
        self.st.saves.restored.clone().unwrap().1
    }
}

/// Every file under `dir` with what it holds.
fn files(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let m = fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                todo.push(p);
            } else if m.is_file() {
                out.insert(p.clone(), fs::read(&p).unwrap());
            }
        }
    }
    out
}

const ROAMING: &str = "drive_c/users/player/AppData/Roaming";
const FARM: &str = "Saves/Farm_1/Farm_1";

/// What was reported: a game in a Wine prefix it shared with others is moved to a new, empty one.
/// Restoring its backup puts the saves where it saves now; the old prefix, still there and still
/// full, and the other games' files in both stay as they are.
#[test]
fn a_restore_follows_the_game_to_its_new_prefix() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    prefix(&new, "player");
    put(&old.join(ROAMING).join("MadeUpValley").join(FARM), b"the real farm");
    put(&old.join(ROAMING).join("OtherGame/save.dat"), b"another game's");
    put(&new.join(ROAMING).join("OtherGame/save.dat"), b"another game's, here");
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);

    let id = w.game(&new, None);
    let (before, others) = (files(&old), files(&new));
    let b = w.st.latest_backup(id).unwrap().path;
    let said = w.restore(id, b.clone()).unwrap();
    assert_eq!(files(&old), before, "nothing in the old prefix changes");
    let mut now = files(&new);
    assert_eq!(now.remove(&new.join(ROAMING).join("MadeUpValley").join(FARM)).unwrap(), b"the real farm");
    assert_eq!(now, others, "nor anything else in the new one");
    assert_eq!(
        said,
        "Saves restored for Made-up Valley. They were backed up from \
         ~/Games/shared/drive_c/users/player/AppData/Roaming/MadeUpValley and are now in \
         ~/Games/valley/drive_c/users/player/AppData/Roaming/MadeUpValley, where the game keeps them today."
    );
    // Again: they are there. And an undo of a restore goes to the new prefix as well.
    assert!(w.restore(id, b.clone()).unwrap().contains("already has every save in this backup"));
    put(&new.join(ROAMING).join("MadeUpValley").join(FARM), b"played on");
    w.restore(id, b).unwrap();
    w.st.count_saves();
    settle(&mut w.st);
    let undo = w.st.backups_of(id).into_iter().find(|b| b.kind == Kind::BeforeRestore).unwrap();
    w.restore(id, undo.path).unwrap();
    assert_eq!(fs::read(new.join(ROAMING).join("MadeUpValley").join(FARM)).unwrap(), b"played on");
    assert_eq!(files(&old), before);
}

/// The launcher was changed for its Flatpak, and the game was played there since: a backup from before goes to
/// the Flatpak's folder, though the old saves are still in the home folder. The question and the result name
/// both, for one game and for several.
#[test]
fn a_backup_from_before_the_flatpak_goes_to_the_flatpaks_folder() {
    let mut w = world(&["<xdgData>/Valley"]);
    let list = w.st.paths.cache_dir.join("save-backups/manifest.json");
    let mut data: Data = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    data.games[0].files[0].when = vec![When { os: Some("linux".into()), store: None }];
    put(&list, &serde_json::to_vec(&data).unwrap());
    let has = br#"{"installed":[{"appName":"77","platform":"linux"}]}"#;
    let app = w.home.join(".var/app/com.heroicgameslauncher.hgl");
    let (old, new) = (w.home.join(".local/share/Valley/slot.sav"), app.join("data/Valley/slot.sav"));
    put(&w.home.join(".config/heroic/gog_store/installed.json"), has);
    put(&old, b"from before");
    library(&mut w, vec![ScannedGame::new(Source::Gog, "77", "Made-up Valley")]);
    let id = id_of(&w, "77");
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap().path;

    fs::remove_dir_all(w.home.join(".config/heroic")).unwrap();
    put(&app.join("config/heroic/gog_store/installed.json"), has);
    put(&new, b"played there");
    w.st.count_newer(id, &b);
    settle(&mut w.st);
    let (goes, other) = ("~/.var/app/com.heroicgameslauncher.hgl/data/Valley", "~/.local/share/Valley");
    let before = format!("This game has saves in two folders here. The backup goes to {goes}; {other} stays as it is.");
    assert_eq!(w.st.left_note(id, &b), Some(before.clone()));
    assert_eq!(w.st.newer_note(id, &b), None, "what is replaced doesn't stay beside it");
    w.st.look_for_offers(&[id]);
    settle(&mut w.st);
    assert!(w.st.latest_notes_now(&[id]).notes.contains(&format!("Made-up Valley: {before}")));

    let after = format!(
        "This game has saves in two folders here. The backup's are in {goes}; those in {other} are as they were."
    );
    let said = w.restore(id, b.clone()).unwrap();
    assert!(said.starts_with("Saves restored for Made-up Valley.") && said.contains(&after), "{said}");
    assert_eq!((fs::read(&old).unwrap(), fs::read(&new).unwrap()), (b"from before".to_vec(), b"from before".to_vec()));
    let said = w.restore(id, b).unwrap();
    assert!(said.contains("already has every save in this backup.") && said.contains(&after), "{said}");
    w.st.restore_latest(&[id]);
    settle(&mut w.st);
    let said = w.st.saves.restored.clone().unwrap().1.unwrap();
    assert!(said.contains("already has every save in its latest backup.") && said.contains(&after), "{said}");
}

/// A new computer: right after a restore, of several games or of one, the Save backups page no longer says that
/// they have no saves here, in either mode.
#[test]
fn restored_games_are_no_longer_said_to_have_no_saves() {
    for mode in [crate::app::Mode::Desktop, crate::app::Mode::Controller] {
        let mut w = world(&["<winAppData>/MadeUpValley"]);
        w.st.mode = mode;
        let steam = w.home.join(".local/share/Steam/steamapps");
        let games = ["4343", "4545", "4646"].map(|n| (n, steam.join("compatdata").join(n).join("pfx")));
        let mut scanned = vec![];
        for (n, p) in &games {
            prefix(p, "steamuser");
            put(&p.join("drive_c/users/steamuser/AppData/Roaming/Tale").join(n).join("slot.sav"), n.as_bytes());
            let mut g = ScannedGame::new(Source::Steam, *n, format!("Unlisted Tale {n}"));
            g.launch = Some(LaunchSpec::Steam { appid: n.parse().unwrap() });
            scanned.push(g);
        }
        library(&mut w, scanned);
        let ids = games.each_ref().map(|(n, _)| id_of(&w, n));
        w.st.back_up_as(&ids, Kind::Manual, false);
        settle(&mut w.st);
        for (_, p) in &games {
            fs::remove_dir_all(p.join("drive_c/users/steamuser/AppData/Roaming/Tale")).unwrap();
        }
        w.st.back_up_all_saves();
        settle(&mut w.st);
        w.st.open_backups_page();
        settle(&mut w.st);
        let left = |w: &World| {
            let v = |l: &[(GameId, String, Outcome)]| l.iter().map(|(id, ..)| *id).collect::<Vec<_>>();
            let listed = v(w.st.saves.left_out.as_ref().unwrap());
            assert_eq!(listed, v(&w.st.saves.last_all.as_ref().unwrap().left), "one count for both");
            listed
        };
        assert_eq!(left(&w).len(), 3);
        w.st.restore_latest(&ids[..2]);
        settle(&mut w.st);
        assert_eq!(left(&w), ids[2..], "several");
        w.page(ids[2]);
        let b = w.st.latest_backup(ids[2]).unwrap().path;
        w.restore(ids[2], b).unwrap();
        assert!(left(&w).is_empty(), "one");
        assert!(w.st.save_status(ids[2]).unwrap().backed_up());
    }
}

/// The other half of the report: a first start in the new prefix is backed up too, so the newest
/// backup holds next to nothing. Restoring it says so and names the earlier one, and the question
/// before it does too.
#[test]
fn a_nearly_empty_newest_backup_names_the_earlier_one() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    prefix(&new, "player");
    put(&old.join(ROAMING).join("MadeUpValley").join(FARM), &[b'f'; 5000]);
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    let real = w.st.latest_backup(id).unwrap();
    assert_eq!(w.st.fuller_backup_note(id, &real.path), None);
    let id = w.game(&new, None);
    put(&new.join(ROAMING).join("MadeUpValley/startup_preferences"), b"prefs");
    w.back_up(id, Kind::AfterPlay);
    let newest = w.st.latest_backup(id).unwrap();
    assert_ne!(newest.path, real.path);
    let said = w.restore(id, newest.path.clone()).unwrap();
    assert!(said.contains("already has every save in this backup. An earlier backup, from "), "{said}");
    assert!(said.contains("holds more: 1 file, 5 KB (this one: 1 file, 5 bytes). It is from when"), "{said}");
    assert_eq!(w.st.fuller_backups_note(&w.st.lists(&[id])).unwrap().split(':').next(), Some("Made-up Valley"));
    // The earlier one brings the saves back.
    w.restore(id, real.path).unwrap();
    assert_eq!(fs::read(new.join(ROAMING).join("MadeUpValley").join(FARM)).unwrap(), [b'f'; 5000]);
}

/// In the same folder, an earlier backup is named only when most of the saves are gone since.
#[test]
fn an_earlier_backup_of_about_the_same_size_is_not_named() {
    let b = |path: &str, created, bytes, root: &str| crate::saves::store::Backup {
        path: path.into(),
        game: Default::default(),
        created,
        clock: created,
        kind: Kind::AfterPlay,
        size: bytes,
        files: 1,
        saves_bytes: bytes,
        newer: false,
        list: String::new(),
        settings: false,
        partial: false,
        store_name: String::new(),
        console: String::new(),
        roots: vec![(root.into(), bytes)],
        save_roots: vec![(root.into(), bytes)],
        by_name: vec![],
        other_pc: false,
        may_go: false,
    };
    let of = |v: &[crate::saves::store::Backup]| fuller(v, &v[0]).map(|b| b.path.clone());
    assert_eq!(of(&[b("new", 9, 100, "/a"), b("old", 1, 300, "/a")]), None);
    assert_eq!(of(&[b("new", 9, 100, "/a"), b("old", 1, 500, "/a")]), Some("old".into()));
    assert_eq!(of(&[b("new", 9, 100, "/a"), b("old", 1, 201, "/b")]), Some("old".into()));
    assert_eq!(of(&[b("new", 9, 100, "/a"), b("old", 1, 150, "/b")]), None);
    let undo = crate::saves::store::Backup { kind: Kind::BeforeRestore, ..b("undo", 1, 500, "/a") };
    assert_eq!(of(&[b("new", 9, 100, "/a"), undo]), None);
}

/// The prefix was renamed or moved: the old one is gone.
#[test]
fn a_renamed_prefix_is_followed() {
    let mut w = world(&["<winDocuments>/My Games/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/renamed"));
    prefix(&old, "player");
    let docs = "drive_c/users/player/Documents/My Games/MadeUpValley/slot.sav";
    put(&old.join(docs), b"first");
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    fs::rename(&old, &new).unwrap();
    put(&new.join(docs), b"second");
    let id = w.game(&new, None);
    let b = w.st.latest_backup(id).unwrap().path;
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(new.join(docs)).unwrap(), b"first");
    assert!(!old.exists(), "the old prefix isn't made again");
}

/// Wine names the Windows user after the player, Proton `steamuser`. With two in the prefix, the
/// one the game has saves for is taken; with none, nothing is restored.
#[test]
fn another_windows_user_name_is_followed() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/proton"));
    prefix(&old, "player");
    put(&old.join(ROAMING).join("MadeUpValley/slot.sav"), b"first");
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    let b = w.st.latest_backup(id).unwrap().path;
    prefix(&new, "steamuser");
    std::os::unix::fs::symlink("steamuser", new.join("drive_c/users/player")).unwrap();
    let there = new.join("drive_c/users/steamuser/AppData/Roaming/MadeUpValley/slot.sav");
    let id = w.game(&new, None);
    w.restore(id, b.clone()).unwrap();
    assert_eq!(fs::read(&there).unwrap(), b"first");
    // Two users, and no saves in either: it can't be told.
    fs::remove_dir_all(there.parent().unwrap()).unwrap();
    fs::remove_file(new.join("drive_c/users/player")).unwrap();
    prefix(&new, "player");
    let before = files(&w.home);
    let why = w.restore(id, b.clone()).unwrap_err();
    assert!(why.contains("the Windows user player, the Windows user steamuser"), "{why}");
    assert!(why.ends_with("Nothing was changed."), "{why}");
    assert_eq!(files(&w.home), before);
    // Started and saved once, as the message says: there.
    put(&there, b"new game");
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(&there).unwrap(), b"first");
    assert!(!new.join(ROAMING).join("MadeUpValley").exists());
}

/// A copied prefix with saves of two users, one of them left over: the backup of one of them
/// doesn't say which the game uses now. The player's own folder does.
#[test]
fn saves_of_two_windows_users_are_not_guessed_between() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/copied"));
    prefix(&old, "player");
    put(&old.join(ROAMING).join("MadeUpValley/slot.sav"), b"first");
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    let b = w.st.latest_backup(id).unwrap().path;
    prefix(&new, "player");
    prefix(&new, "steamuser");
    let live = new.join("drive_c/users/steamuser/AppData/Roaming/MadeUpValley");
    put(&new.join(ROAMING).join("MadeUpValley/slot.sav"), b"left over");
    put(&live.join("slot.sav"), b"live");
    let id = w.game(&new, None);
    let before = files(&w.home);
    let why = w.restore(id, b.clone()).unwrap_err();
    assert!(why.contains("more than one that could be it") && why.contains("Add folder…"), "{why}");
    assert_eq!(files(&w.home), before);
    w.st.add_own_save_folder(id, live.clone());
    settle(&mut w.st);
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(live.join("slot.sav")).unwrap(), b"first");
    assert_eq!(fs::read(new.join(ROAMING).join("MadeUpValley/slot.sav")).unwrap(), b"left over");
}

/// The library's folder for the game became one inside the old one, and the old saves are there
/// yet: the game didn't move, so nothing is made in a new place and called restored.
#[test]
fn another_folder_of_the_same_install_is_not_a_move() {
    let mut w = world(&["<base>/Saves"]);
    let pfx = w.home.join("Games/pfx");
    prefix(&pfx, "player");
    let install = w.home.join("Games/Valley");
    put(&install.join("Saves/slot.sav"), b"first");
    put(&install.join("bin/valley.exe"), b"MZ");
    let id = w.game(&pfx, Some(&install));
    w.back_up(id, Kind::AfterPlay);
    let b = w.st.latest_backup(id).unwrap().path;
    put(&install.join("Saves/slot.sav"), b"second");
    let id = w.game(&pfx, Some(&install.join("bin")));
    let before = files(&w.home);
    let why = w.restore(id, b.clone()).unwrap_err();
    assert!(why.contains("can't tell where the game saves now"), "{why}");
    assert_eq!(files(&w.home), before);
    // The same with the saves gone, when a restore is wanted most.
    fs::remove_dir_all(install.join("Saves")).unwrap();
    assert!(w.restore(id, b.clone()).is_err());
    assert!(!install.join("bin/Saves").exists() && !install.join("Saves").exists());
    // As the message says.
    fs::create_dir_all(install.join("Saves")).unwrap();
    w.st.add_own_save_folder(id, install.join("Saves"));
    settle(&mut w.st);
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(install.join("Saves/slot.sav")).unwrap(), b"first");
    assert!(!install.join("bin/Saves").exists());
}

/// The player's own folder in a prefix Lodestar didn't know was the game's: taken, until the game
/// has saves in the prefix it runs in now.
#[test]
fn an_own_folder_in_another_prefix_is_asked_about() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (known, other) = (w.home.join("Games/known"), w.home.join("Games/other"));
    prefix(&known, "player");
    prefix(&other, "player");
    let mine = other.join(ROAMING).join("MadeUpValley");
    put(&mine.join("slot.sav"), b"first");
    let id = w.game(&known, None);
    w.st.add_own_save_folder(id, mine.clone());
    settle(&mut w.st);
    w.back_up(id, Kind::AfterPlay);
    let b = w.st.latest_backup(id).unwrap().path;
    put(&mine.join("slot.sav"), b"second");
    w.restore(id, b.clone()).unwrap();
    assert_eq!(fs::read(mine.join("slot.sav")).unwrap(), b"first");
    put(&known.join(ROAMING).join("MadeUpValley/slot.sav"), b"in its prefix");
    let before = files(&w.home);
    let why = w.restore(id, b).unwrap_err();
    assert!(why.contains("take it out of its Save folders and choices"), "{why}");
    assert_eq!(files(&w.home), before);
}

/// Wine links a prefix's Documents to the home folder's, Proton doesn't: saves in Documents go
/// from one to the other, both ways.
#[test]
fn a_linked_documents_folder_is_followed_both_ways() {
    for linked_first in [true, false] {
        let mut w = world(&["<winDocuments>/MadeUpValley"]);
        let (linked, real) = (w.home.join("Games/linked"), w.home.join("Games/real"));
        for p in [&linked, &real] {
            prefix(p, "player");
        }
        let docs = w.home.join("Documents");
        fs::create_dir_all(&docs).unwrap();
        fs::remove_dir(linked.join("drive_c/users/player/Documents")).unwrap();
        std::os::unix::fs::symlink(&docs, linked.join("drive_c/users/player/Documents")).unwrap();
        let in_linked = docs.join("MadeUpValley/slot.sav");
        let in_real = real.join("drive_c/users/player/Documents/MadeUpValley/slot.sav");
        let (from, to, old, new) =
            if linked_first { (&in_linked, &in_real, &linked, &real) } else { (&in_real, &in_linked, &real, &linked) };
        put(from, b"first");
        let id = w.game(old, None);
        w.back_up(id, Kind::AfterPlay);
        let id = w.game(new, None);
        let b = w.st.latest_backup(id).unwrap().path;
        w.restore(id, b).unwrap();
        assert_eq!(fs::read(to).unwrap(), b"first", "linked first: {linked_first}");
        assert_eq!(files(&w.home).values().filter(|v| *v == b"first").count(), 2);
    }
}

/// A Windows folder the new prefix doesn't have yet is made; a link to nowhere in its place isn't
/// followed or replaced.
#[test]
fn a_folder_the_new_prefix_lacks_is_made() {
    let mut w = world(&["<home>/Saved Games/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    prefix(&new, "player");
    let slot = "drive_c/users/player/Saved Games/MadeUpValley/slot.sav";
    put(&old.join(slot), b"first");
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    let id = w.game(&new, None);
    let b = w.st.latest_backup(id).unwrap().path;
    let link = new.join("drive_c/users/player/Saved Games");
    std::os::unix::fs::symlink(w.home.join("nowhere"), &link).unwrap();
    assert!(w.restore(id, b.clone()).is_err());
    assert!(!w.home.join("nowhere").exists() && fs::symlink_metadata(&link).unwrap().is_symlink());
    fs::remove_file(&link).unwrap();
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(new.join(slot)).unwrap(), b"first");
}

/// Set to run in a prefix that isn't there yet, or in none that is known: nothing is written, also
/// when its install folder is still in the old prefix.
#[test]
fn a_prefix_not_made_yet_is_waited_for() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    let install = old.join("drive_c/GOG Games/Valley");
    put(&install.join("valley.exe"), b"MZ");
    let slot = old.join(ROAMING).join("MadeUpValley/slot.sav");
    put(&slot, b"first");
    let id = w.game(&old, Some(&install));
    w.back_up(id, Kind::AfterPlay);
    put(&slot, b"second");
    let id = w.game(&new, Some(&install));
    let b = w.st.latest_backup(id).unwrap().path;
    let before = files(&w.home);
    let why = w.restore(id, b.clone()).unwrap_err();
    assert!(why.contains("which isn't there yet. Start the game once"), "{why}");
    assert_eq!(files(&w.home), before);
    // Made, with no user in it yet.
    fs::create_dir_all(new.join("drive_c")).unwrap();
    assert!(w.restore(id, b.clone()).unwrap_err().contains("has no user folder yet"));
    prefix(&new, "player");
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(new.join(ROAMING).join("MadeUpValley/slot.sav")).unwrap(), b"first");
    assert_eq!(fs::read(&slot).unwrap(), b"second");
}

/// Saves in the game's own folder on a prefix's drive: installed again under another name (and in
/// another prefix), they go into the folder it has now; when the game stayed where it was and only
/// its prefix changed, they stay beside it.
#[test]
fn saves_beside_the_program_follow_its_folder() {
    let mut w = world(&["<base>/Saves", "<base>/options.ini"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    prefix(&new, "player");
    let first = old.join("drive_c/GOG Games/Valley");
    put(&first.join("Saves/slot.sav"), b"first");
    put(&first.join("options.ini"), b"first options");
    let id = w.game(&old, Some(&first));
    w.back_up(id, Kind::AfterPlay);
    let b = w.st.latest_backup(id).unwrap().path;
    // Only the prefix changed.
    put(&first.join("Saves/slot.sav"), b"second");
    let id = w.game(&new, Some(&first));
    w.restore(id, b.clone()).unwrap();
    assert_eq!(fs::read(first.join("Saves/slot.sav")).unwrap(), b"first");
    assert!(!new.join("drive_c/GOG Games").exists());
    // Installed again elsewhere.
    let again = new.join("drive_c/Program Files/Made-up Valley");
    put(&again.join("valley.exe"), b"MZ");
    let id = w.game(&new, Some(&again));
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(again.join("Saves/slot.sav")).unwrap(), b"first");
    assert_eq!(fs::read(again.join("options.ini")).unwrap(), b"first options");
    assert!(!new.join("drive_c/GOG Games").exists());
}

/// A game with no prefix (or outside it) whose install folder moved.
#[test]
fn a_moved_install_folder_is_followed() {
    let mut w = world(&["<base>/save"]);
    let pfx = w.home.join("Games/pfx");
    prefix(&pfx, "player");
    let (old, new) = (w.home.join("Games/Valley"), w.home.join("Games/Made-up Valley 2"));
    put(&old.join("save/slot.sav"), b"first");
    let id = w.game(&pfx, Some(&old));
    w.back_up(id, Kind::AfterPlay);
    let b = w.st.latest_backup(id).unwrap().path;
    // Gone, and not installed anywhere yet.
    fs::remove_dir_all(&old).unwrap();
    let id = w.game(&pfx, Some(&new));
    assert!(w.restore(id, b.clone()).unwrap_err().contains("Install the game, then restore again"));
    assert!(!new.exists() && !old.exists());
    fs::create_dir_all(&new).unwrap();
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(new.join("save/slot.sav")).unwrap(), b"first");
    assert!(!old.exists());
}

/// The player's own folder for the game, in the prefix it left.
#[test]
fn the_players_own_folder_is_followed() {
    let mut w = world(&["<winAppData>/Elsewhere"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    prefix(&new, "steamuser");
    let mine = old.join("drive_c/users/player/AppData/Local/ValleyData");
    put(&mine.join("slot.sav"), b"first");
    let id = w.game(&old, None);
    w.st.add_own_save_folder(id, mine.clone());
    settle(&mut w.st);
    w.back_up(id, Kind::AfterPlay);
    let b = w.st.latest_backup(id).unwrap().path;
    put(&mine.join("slot.sav"), b"second");
    let id = w.game(&new, None);
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(mine.join("slot.sav")).unwrap(), b"second", "the old prefix is left alone");
    let there = new.join("drive_c/users/steamuser/AppData/Local/ValleyData/slot.sav");
    assert_eq!(fs::read(there).unwrap(), b"first");
}

/// A backup without portable names (or with ones that don't fit its paths): the prefix is told by
/// its `drive_c`; a folder that is still the game's is taken as it is; any other is refused.
#[test]
fn a_backup_without_portable_names_is_followed_or_refused() {
    use crate::saves::{archive, store};
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    prefix(&new, "player");
    let id = w.game(&new, None);
    let game = w.st.game_info(w.st.library.get(id).unwrap()).game;
    let folder = w.st.config.save_backups.folder.clone().unwrap();
    let make = |root: &Path, portable: &str, when: i64| {
        put(&root.join("slot.sav"), b"first");
        let plan = archive::Plan {
            game: game.clone(),
            kind: Kind::Manual,
            created: when,
            roots: vec![archive::RootIn {
                path: root.to_path_buf(),
                portable: portable.into(),
                files: vec!["slot.sav".into()],
            }],
            skipped: vec![],
        };
        let path = store::new_path(&store::game_dir(&folder, &game), when);
        archive::write(&path, &plan).unwrap();
        put(&root.join("slot.sav"), b"second");
        path
    };
    let was = old.join(ROAMING).join("MadeUpValley");
    let to = new.join(ROAMING).join("MadeUpValley/slot.sav");
    let bad = "<prefix>/drive_c/users/player/AppData/Roaming/../../../../../../.config";
    for (n, portable) in ["", "<prefix>/drive_c/somewhere/else", bad].into_iter().enumerate() {
        let b = make(&was, portable, 1_000 + n as i64);
        let _ = fs::remove_file(&to);
        w.restore(id, b).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"first", "{portable}");
        assert_eq!(fs::read(was.join("slot.sav")).unwrap(), b"second", "{portable}");
    }
    // Still where the game saves: as it is.
    let b = make(to.parent().unwrap(), "", 2_000);
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(&to).unwrap(), b"first");
    // Not one of its folders, and nothing says where it would be.
    let stray = w.home.join("stray");
    let b = make(&stray, "", 3_000);
    let why = w.restore(id, b).unwrap_err();
    assert!(why.contains("isn't one of the game's save folders") && why.contains("Add folder…"), "{why}");
    assert_eq!(fs::read(stray.join("slot.sav")).unwrap(), b"second");
}

/// Saves of two Windows users can't both go to the one the new prefix has.
#[test]
fn two_users_saves_are_not_mixed() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    prefix(&old, "steamuser");
    prefix(&new, "steamuser");
    for u in ["player", "steamuser"] {
        let slot = format!("drive_c/users/{u}/AppData/Roaming/MadeUpValley/slot.sav");
        put(&old.join(slot), u.as_bytes());
    }
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    let b = w.st.latest_backup(id).unwrap().path;
    let id = w.game(&new, None);
    let before = files(&w.home);
    let why = w.restore(id, b.clone()).unwrap_err();
    assert!(why.contains("two different sets of saves"), "{why}");
    assert_eq!(files(&w.home), before);
    // In the prefix they came from, each goes back to its own.
    for u in ["player", "steamuser"] {
        let slot = format!("drive_c/users/{u}/AppData/Roaming/MadeUpValley/slot.sav");
        put(&old.join(slot), b"since");
    }
    let id = w.game(&old, None);
    w.restore(id, b).unwrap();
    assert_eq!(files(&w.home), before);
}

/// The game's new prefix isn't made yet, or has no user: "Restore latest" says to start it first, on
/// the page with why; nothing is changed.
#[test]
fn restore_latest_says_which_games_to_start_first() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    put(&old.join(ROAMING).join("MadeUpValley/slot.sav"), b"first");
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    let id = w.game(&new, None);
    for made in [false, true] {
        if made {
            fs::create_dir_all(new.join("drive_c")).unwrap();
        }
        let before = files(&w.home);
        w.st.restore_latest(&[id]);
        settle(&mut w.st);
        let (line, why) = w.st.saves.batch.as_ref().unwrap().start_first().expect("told apart");
        assert_eq!(line, "Start Made-up Valley once, close it, then restore again.");
        assert!(why.contains(&new.display().to_string()), "{why}");
        let toast = w.st.toasts.iter().last().unwrap().text.clone();
        assert_eq!(toast, "Made-up Valley needs to be started once first.");
        assert_eq!(files(&w.home), before);
    }
}

/// `WINEPREFIX` in the game's own launch options (or command) is the prefix it runs in.
#[test]
fn a_prefix_in_the_launch_options_counts() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/my valley"));
    prefix(&old, "player");
    prefix(&new, "player");
    let slot = "MadeUpValley/slot.sav";
    put(&old.join(ROAMING).join(slot), b"first");
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    put(&old.join(ROAMING).join(slot), b"second");
    let o = crate::model::LaunchOverride {
        options: format!("WINEPREFIX=\"{}\" %command%", new.display()),
        ..Default::default()
    };
    crate::db::Db::open(&w.st.paths.db_file()).unwrap().set_launch_override(id, Some(&o)).unwrap();
    w.st.reload_library();
    let b = w.st.latest_backup(id).unwrap().path;
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(new.join(ROAMING).join(slot)).unwrap(), b"first");
    assert_eq!(fs::read(old.join(ROAMING).join(slot)).unwrap(), b"second");
}

impl World {
    /// The game's page is open: what it says of its saves.
    fn page(&mut self, id: GameId) -> SaveStatus {
        self.st.look_for_page(id);
        settle(&mut self.st);
        self.st.save_status(id).unwrap()
    }
}

/// Two backups of the farm, spring then summer, the saves lost since, and its page open.
fn two_seasons() -> (World, GameId, PathBuf, [PathBuf; 2]) {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let p = w.home.join("Games/valley");
    prefix(&p, "player");
    let farm = p.join(ROAMING).join("MadeUpValley").join(FARM);
    let id = w.game(&p, None);
    let made = [&b"spring"[..], b"summer, later"].map(|b| {
        put(&farm, b);
        w.back_up(id, Kind::AfterPlay);
        w.st.latest_backup(id).unwrap().path
    });
    assert_ne!(made[0], made[1]);
    put(&farm, b"lost it all");
    assert!(matches!(w.page(id), SaveStatus::Changed { .. }));
    (w, id, farm, made)
}

/// The game's page follows a restore of its newest backup, also one of several games.
#[test]
fn the_page_says_backed_up_after_restoring_the_newest() {
    let (mut w, id, farm, [_, summer]) = two_seasons();
    w.restore(id, summer).unwrap();
    assert!(w.st.save_status(id).unwrap().backed_up(), "{:?}", w.st.save_status(id));
    put(&farm, b"autumn");
    w.st.restore_latest(&[id]);
    settle(&mut w.st);
    assert!(w.st.save_status(id).unwrap().backed_up(), "{:?}", w.st.save_status(id));
}

/// … and of an earlier one, or of the saves from before a restore: they are in a backup as well.
#[test]
fn the_page_says_backed_up_after_restoring_an_earlier_one() {
    let (mut w, id, farm, [spring, _]) = two_seasons();
    w.restore(id, spring.clone()).unwrap();
    // The time said is that of the backup that has these saves.
    let made = w.st.backups_of(id).into_iter().find(|b| b.path == spring).unwrap().created;
    assert!(matches!(w.st.save_status(id), Some(SaveStatus::BackedUp { when, .. }) if when == made));
    w.st.count_saves();
    settle(&mut w.st);
    let undo = w.st.backups_of(id).into_iter().find(|b| b.kind == Kind::BeforeRestore).unwrap();
    w.restore(id, undo.path).unwrap();
    assert_eq!(fs::read(&farm).unwrap(), b"lost it all");
    assert!(w.st.save_status(id).unwrap().backed_up(), "{:?}", w.st.save_status(id));
    // Of the same size as spring's, but not what any backup has.
    put(&farm, b"winter");
    w.st.look_again(id);
    settle(&mut w.st);
    assert!(matches!(w.st.save_status(id), Some(SaveStatus::Changed { .. })));
}

/// The size limits leave the backup just restored, though it is the oldest.
#[test]
fn the_limits_leave_the_backup_just_restored() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let p = w.home.join("Games/valley");
    prefix(&p, "player");
    let farm = p.join(ROAMING).join("MadeUpValley").join(FARM);
    let id = w.game(&p, None);
    w.st.config.save_backups.game_limit_mb = Some(1);
    let mut x = 7u64;
    let mut noise = || -> Vec<u8> {
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        };
        (0..300_000).map(|_| next()).collect()
    };
    for _ in 0..3 {
        put(&farm, &noise());
        w.back_up(id, Kind::AfterPlay);
    }
    put(&farm, &noise());
    let oldest = w.st.backups_of(id).last().unwrap().path.clone();
    assert_eq!(w.st.backups_of(id).len(), 3);
    w.restore(id, oldest.clone()).unwrap();
    assert!(oldest.exists(), "the one just restored");
    // Nor do later backups, of any game and also after Lodestar was closed: the save may be spoiled
    // once more.
    w.st.saves = SavesState::default();
    for _ in 0..2 {
        put(&farm, &noise());
        w.back_up(id, Kind::AfterPlay);
        assert!(oldest.exists());
    }
    // Until another one is restored.
    let newest = w.st.latest_backup(id).unwrap().path;
    put(&farm, &noise());
    w.restore(id, newest).unwrap();
    assert!(!oldest.exists(), "only the last one");
}

/// A restore asked for while a backup is being made waits for it: the limits applied after that
/// backup leave the one it is to restore.
#[test]
fn a_backup_that_waits_to_be_restored_is_not_removed_first() {
    let (mut w, id, farm, [spring, _]) = two_seasons();
    w.st.config.save_backups.set_keep_rule(crate::saves::rules::Keep::Last(2));
    put(&farm, b"spoiled");
    w.st.back_up_as(&[id], Kind::Manual, true);
    w.st.restore_saves(id, spring.clone());
    settle(&mut w.st);
    assert!(matches!(&w.st.saves.restored, Some((_, Ok(_)))), "{:?}", w.st.saves.restored);
    assert_eq!(fs::read(&farm).unwrap(), b"spring");
    assert!(spring.exists());
    // Also while the question about it is open, and no longer once it is answered.
    let wanted = |w: &World| w.st.saves_limits().wanted.contains(&spring);
    assert!(!wanted(&w));
    w.st.count_newer(id, &spring);
    assert!(wanted(&w));
    settle(&mut w.st);
    // The copies from other PCs' saves aren't thinned while its saves are restored, or come from one.
    let busy = |w: &World| w.st.saves_limits().busy;
    assert!(busy(&w).is_empty());
    let key = w.st.config.save_backups.key(w.st.library.get(id).unwrap());
    w.st.sharing.exchanges.under_way = Some(id);
    assert_eq!(busy(&w), [key.clone()].into());
    w.st.sharing.exchanges.under_way = None;
    w.st.restore_saves(id, spring.clone());
    assert_eq!(busy(&w), [key].into());
    settle(&mut w.st);
    assert!(busy(&w).is_empty());
}

/// The page of a game added again shows its backups though it was open before they were listed.
#[test]
fn a_page_open_before_the_backups_are_listed_finds_an_added_again_games() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    prefix(&new, "player");
    put(&old.join(ROAMING).join("MadeUpValley").join(FARM), b"the farm");
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    // Added again: another id, in a new prefix.
    let mut g = ScannedGame::new(Source::Desktop, "valley-2.desktop", "Made-up Valley");
    g.launch = Some(LaunchSpec::Command {
        program: "wine".into(),
        args: vec!["valley.exe".into()],
        cwd: None,
        env: vec![("WINEPREFIX".into(), new.to_string_lossy().into_owned())],
    });
    let mut db = crate::db::Db::open(&w.st.paths.db_file()).unwrap();
    db.merge_scan(&[g], &[Source::Desktop]).unwrap();
    w.st.reload_library();
    let id = w.st.library.games.iter().find(|g| g.source_id == "valley-2.desktop").unwrap().id;
    w.st.saves.totals = None;
    w.page(id);
    w.st.count_saves();
    settle(&mut w.st);
    assert!(matches!(w.st.save_status(id), Some(SaveStatus::InBackups { .. })), "{:?}", w.st.save_status(id));
    assert_eq!(w.st.page_saves(id).unwrap().backups.len(), 1);
}

/// Save backups switched off and on: the page looks again.
#[test]
fn the_page_looks_again_after_save_backups_were_off() {
    let (mut w, id, farm, [_, summer]) = two_seasons();
    w.restore(id, summer).unwrap();
    assert!(w.page(id).backed_up());
    for on in [false, true] {
        w.st.config.save_backups.enabled = on;
        w.st.saves_switched();
        put(&farm, b"played while they were off");
    }
    settle(&mut w.st);
    assert!(matches!(w.page(id), SaveStatus::Changed { .. }));
}

/// A made-up game with saves in two folders, both in a backup.
fn two_folders() -> (World, GameId, [PathBuf; 2]) {
    let mut w = world(&["<winAppData>/MadeUpValley", "<winDocuments>/Valley"]);
    let p = w.home.join("Games/valley");
    prefix(&p, "player");
    let (a, b) = (p.join(ROAMING).join("MadeUpValley"), p.join("drive_c/users/player/Documents/Valley"));
    put(&a.join(FARM), b"the farm");
    put(&b.join("photo.sav"), b"a photo");
    let id = w.game(&p, None);
    w.back_up(id, Kind::AfterPlay);
    assert!(w.page(id).backed_up());
    (w, id, [a, b])
}

/// One of its save folders left out: what a backup has from it isn't a change.
#[test]
fn a_folder_left_out_after_a_backup_is_no_change() {
    let (mut w, id, [_, b]) = two_folders();
    w.st.leave_out_save_folder(id, b);
    settle(&mut w.st);
    assert!(w.st.save_status(id).unwrap().backed_up(), "{:?}", w.st.save_status(id));
}

/// … and a restore of that backup leaves it as it is, also a folder the list names, or one in it.
#[test]
fn a_restore_writes_nothing_in_a_folder_left_out() {
    let (mut w, id, [a, b]) = two_folders();
    let (farm, photo, deep) = (a.join(FARM), b.join("photo.sav"), a.join("Mods/config.sav"));
    put(&deep, b"a mod's");
    w.back_up(id, Kind::Manual);
    let all = w.st.latest_backup(id).unwrap();
    assert_eq!(all.files, 3);
    w.st.leave_out_save_folder(id, b.clone());
    w.st.leave_out_save_folder(id, a.join("Mods"));
    settle(&mut w.st);
    let spoil = |w: &mut World| {
        for f in [&farm, &photo, &deep] {
            put(f, b"since");
        }
        w.st.saves.newer = None;
        w.st.count_newer(id, &all.path);
        settle(&mut w.st);
        w.st.left_note(id, &all.path)
    };
    let now = || [&farm, &photo, &deep].map(|f| String::from_utf8(fs::read(f).unwrap()).unwrap());
    let note = spoil(&mut w).unwrap();
    assert!(note.contains("Valley won't be put back") && note.contains("Mods won't be put back"), "{note}");
    let said = w.restore(id, all.path.clone()).unwrap();
    assert!(said.contains("you left that folder out"), "{said}");
    assert_eq!(now(), ["the farm", "since", "since"]);
    let said = w.restore(id, all.path.clone()).unwrap();
    assert!(said.contains("already has every other save") && said.contains("you left that folder out"), "{said}");
    // Included again, all of it comes back.
    w.st.include_save_folder(id, &b);
    w.st.include_save_folder(id, &a.join("Mods"));
    settle(&mut w.st);
    assert_eq!(spoil(&mut w), None);
    w.restore(id, all.path.clone()).unwrap();
    assert_eq!(now(), ["the farm", "a photo", "a mod's"]);
    // Everything left out: nothing is changed, and it says why.
    for f in [&a, &b] {
        w.st.leave_out_save_folder(id, f.clone());
    }
    settle(&mut w.st);
    spoil(&mut w);
    let why = w.restore(id, all.path.clone()).unwrap_err();
    assert!(why.contains("you left that folder out"), "{why}");
    assert_eq!(now(), ["since"; 3]);
}

/// Every save folder left out: said as that, not as having no saves here.
#[test]
fn a_game_whose_folders_are_left_out_still_has_saves() {
    let (mut w, id, folders) = two_folders();
    for f in &folders {
        w.st.leave_out_save_folder(id, f.clone());
        settle(&mut w.st);
    }
    let said = w.st.save_status(id).unwrap().line(0);
    assert!(said.contains("you left out every folder") && said.starts_with("No longer"), "{said}");
    // They really are gone: they are in the backups.
    for f in &folders {
        fs::remove_dir_all(f).unwrap();
    }
    w.st.look_again(id);
    settle(&mut w.st);
    assert!(matches!(w.st.save_status(id), Some(SaveStatus::InBackups { .. })));
}

/// One folder left out, and the saves in the other lost: they are in the backups, whatever is left
/// in the folder that was left out.
#[test]
fn lost_saves_are_said_to_be_in_the_backups_beside_a_left_out_folder() {
    let (mut w, id, [a, b]) = two_folders();
    w.st.leave_out_save_folder(id, b);
    settle(&mut w.st);
    fs::remove_dir_all(&a).unwrap();
    w.st.look_again(id);
    settle(&mut w.st);
    assert!(matches!(w.st.save_status(id), Some(SaveStatus::InBackups { .. })), "{:?}", w.st.save_status(id));
}

/// Its prefix was made again and only its settings are there: the saves are in the backups.
#[test]
fn a_game_with_only_settings_left_has_its_saves_in_the_backups() {
    let mut w = world(&["<winDocuments>/Maker/Valley/SaveData", "<winDocuments>/Maker/Valley/Config"]);
    let list = w.st.paths.cache_dir.join("save-backups/manifest.json");
    let mut data: Data = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    data.games[0].files[1].tags = vec!["config".into()];
    put(&list, &serde_json::to_vec(&data).unwrap());
    let p = w.home.join("Games/shared");
    prefix(&p, "player");
    let valley = p.join("drive_c/users/player/Documents/Maker/Valley");
    put(&valley.join("Config/UserEngine.ini"), b"[engine]");
    put(&valley.join("SaveData/1.qsd"), b"the save");
    let id = w.game(&p, None);
    w.back_up(id, Kind::AfterPlay);
    fs::remove_dir_all(valley.join("SaveData")).unwrap();
    let said = w.page(id);
    assert!(matches!(said, SaveStatus::InBackups { .. }), "{said:?}");
    // Also once its settings were backed up again: that backup isn't of its saves.
    let saves = w.st.latest_backup(id).unwrap();
    put(&valley.join("Config/UserEngine.ini"), b"[engine] changed");
    w.back_up(id, Kind::AfterPlay);
    assert!(w.st.backups_of(id)[0].settings && !saves.settings);
    let said = w.page(id);
    assert!(matches!(said, SaveStatus::InBackups { when, settings: false } if when == saves.created), "{said:?}");
    assert_eq!(w.st.latest_backup(id).unwrap().path, saves.path, "what \"Restore saves\" puts back");
}

/// In another prefix than when it was backed up, the page compares the saves there, as a restore
/// does: the same ones are backed up.
#[test]
fn the_page_and_a_restore_agree_after_a_move_to_another_prefix() {
    let mut w = world(&["<winDocuments>/Maker/Valley", "<winAppData>/MadeUpValley"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    prefix(&new, "steamuser");
    let docs = "Documents/Maker/Valley";
    put(&old.join("drive_c/users/player").join(docs).join("Config/User.ini"), b"[user]");
    put(&old.join(ROAMING).join("MadeUpValley").join(FARM), b"the farm");
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    let b = w.st.latest_backup(id).unwrap().path;

    let id = w.game(&new, None);
    let user = new.join("drive_c/users/steamuser");
    // The game wrote its folder's name in another case there.
    put(&user.join("Documents/maker/valley/Config/User.ini"), b"[user]");
    w.restore(id, b.clone()).unwrap();
    let said = w.page(id);
    assert!(said.backed_up(), "{said:?}");
    assert_eq!(
        w.restore(id, b.clone()).unwrap(),
        "Nothing to restore: Made-up Valley already has every save in this backup."
    );
    assert!(w.st.save_status(id).unwrap().backed_up());
    // A save the backup has, played on under other capitals: replaced, so it isn't said to stay.
    let valley = user.join("AppData/Roaming/MadeUpValley");
    fs::remove_dir_all(&valley).unwrap();
    put(&valley.join("saves/farm_1/farm_1"), b"played on");
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    fs::File::options().write(true).open(valley.join("saves/farm_1/farm_1")).unwrap().set_modified(later).unwrap();
    w.st.count_newer(id, &b);
    settle(&mut w.st);
    assert_eq!(w.st.newer_note(id, &b), None);
    w.restore(id, b.clone()).unwrap();
    assert_eq!(fs::read(valley.join("saves/farm_1/farm_1")).unwrap(), b"the farm");
    assert!(w.page(id).backed_up(), "{:?}", w.st.save_status(id));
    // A save made since: worth a backup, and the restore doesn't say they are the same.
    put(&valley.join("saves/Farm_2/Farm_2"), b"another");
    assert_eq!(
        w.restore(id, b).unwrap(),
        "Nothing to restore: Made-up Valley already has every save in this backup. 1 other file(s) in the save \
         folders that the backup doesn't have were left as they are."
    );
    assert!(matches!(w.st.save_status(id), Some(SaveStatus::Changed { .. })));
    // The scheduled backup keeps them from where they are now.
    w.back_up(id, Kind::Timed);
    assert_eq!(w.st.backups_of(id).iter().filter(|b| b.kind == Kind::Timed).count(), 1);
}

/// Reported: the list knows where a game keeps its settings and its saves, and its saves are
/// elsewhere (a program that stands in for its store keeps them). Settings alone aren't its saves:
/// said, and still backed up.
#[test]
fn a_game_with_only_settings_found_is_not_said_to_be_backed_up() {
    let mut w = world(&["<winDocuments>/Maker/Valley/SaveData", "<winDocuments>/Maker/Valley/Config"]);
    let list = w.st.paths.cache_dir.join("save-backups/manifest.json");
    let mut data: Data = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    data.games[0].files[1].tags = vec!["config".into()];
    put(&list, &serde_json::to_vec(&data).unwrap());
    let p = w.home.join("Games/shared");
    prefix(&p, "player");
    let valley = p.join("drive_c/users/player/Documents/Maker/Valley");
    put(&valley.join("Config/UserEngine.ini"), b"[engine]");
    let id = w.game(&p, None);
    w.back_up(id, Kind::AfterPlay);
    assert_eq!(w.st.backups_of(id).len(), 1, "the settings are backed up");
    let mark = |w: &World| mark_of(&w.st.saves, &w.st.config.save_backups, w.st.library.get(id).unwrap());
    w.st.config.save_backups.show_mark = true;
    assert_eq!(mark(&w), None, "nor marked as backed up in the lists");
    let said = w.page(id);
    assert!(!said.backed_up() && said.line(0).starts_with("Only this game's settings were found"), "{said:?}");
    // The player adds the folder, or the game saves where the list says: backed up.
    let own = p.join("drive_c/users/player/AppData/Local/SomeStore/41410");
    put(&own.join("save0.qsd"), b"the save");
    w.st.add_own_save_folder(id, own.clone());
    w.back_up(id, Kind::AfterPlay);
    assert!(w.st.save_status(id).unwrap().backed_up(), "{:?}", w.st.save_status(id));
    w.st.remove_own_save_folder(id, &own);
    settle(&mut w.st);
    assert!(!w.st.save_status(id).unwrap().backed_up());
    put(&valley.join("SaveData/1.qsd"), b"the save");
    w.back_up(id, Kind::AfterPlay);
    assert!(w.st.save_status(id).unwrap().backed_up(), "{:?}", w.st.save_status(id));
}

/// The list names only the folder, and all there is are settings and logs by their names: said, and
/// still backed up. Also of a backup from before that was told, which nothing would replace.
#[test]
fn settings_and_logs_in_a_save_folder_are_not_said_to_be_saves() {
    for files in [&["saves/keyBind.bnd"][..], &["AppConfig.ini", "Player.log"]] {
        for from_before in [false, true] {
            let mut w = world(&["<winDocuments>/Maker/Valley"]);
            w.st.config.save_backups.show_mark = true;
            let p = w.home.join("Games/shared");
            prefix(&p, "player");
            let valley = p.join("drive_c/users/player/Documents/Maker/Valley");
            files.iter().for_each(|f| put(&valley.join(f), b"not a save"));
            let id = w.game(&p, None);
            let mark = |w: &World| mark_of(&w.st.saves, &w.st.config.save_backups, w.st.library.get(id).unwrap());
            if from_before {
                let b = w.st.library.get(id).map(|g| w.st.game_info(g).game).unwrap();
                let plan = crate::saves::archive::Plan {
                    game: b.clone(),
                    kind: Kind::AfterPlay,
                    created: 1_700_000_000,
                    roots: vec![crate::saves::archive::RootIn {
                        path: valley.clone(),
                        portable: String::new(),
                        files: files.iter().map(PathBuf::from).collect(),
                    }],
                    skipped: vec![],
                };
                let dir = crate::saves::store::game_dir(w.st.config.save_backups.folder.as_ref().unwrap(), &b);
                fs::create_dir_all(&dir).unwrap();
                let path = crate::saves::store::new_path(&dir, plan.created);
                crate::saves::archive::write_about(&path, &plan, &Default::default()).unwrap();
            }
            w.back_up(id, Kind::AfterPlay);
            assert_eq!(w.st.backups_of(id).len(), 1, "{files:?}: backed up");
            assert_eq!(mark(&w), None, "{files:?} {from_before}");
            let said = w.page(id);
            assert_eq!(said, SaveStatus::OnlySettings { registry: false }, "{files:?} {from_before}");
            assert!(w.st.latest_backup(id).unwrap().settings);
            assert!(w.st.backed_up_games()[0].only_settings(), "the Save backups page");
            let toasts = w.st.toasts.iter().map(|t| t.text.clone()).collect::<Vec<_>>();
            assert!(!toasts.iter().any(|t| t.starts_with("Saves backed up")), "{toasts:?}");
            w.back_up(id, Kind::Manual);
            let t = w.st.toasts.iter().last().unwrap().text.clone();
            assert!(t.ends_with("last backup. It has only its settings, no saves were found."), "{t}");
            // Those gone too (a new computer): what the backup has is said before and after a restore.
            files.iter().for_each(|f| fs::remove_file(valley.join(f)).unwrap());
            w.st.saves.page_view = None;
            let said = w.page(id);
            assert!(matches!(said, SaveStatus::InBackups { settings: true, .. }), "{said:?}");
            assert!(said.line(0).contains("has only this game's settings, not its saves"), "{}", said.line(0));
            let latest = w.st.latest_backup(id).unwrap();
            assert_eq!(latest.what(), "settings");
            assert!(
                w.st.settings_backups_note(&w.st.lists(&[id]))
                    .is_some_and(|n| n.contains("only settings, not the saves"))
            );
            let done = w.restore(id, latest.path).unwrap();
            assert!(done.starts_with("Settings restored for Made-up Valley. Its saves aren't in that"), "{done}");
            w.st.restore_latest(&[id]);
            settle(&mut w.st);
            files.iter().for_each(|f| fs::remove_file(valley.join(f)).unwrap());
            w.st.restore_latest(&[id]);
            settle(&mut w.st);
            let batch = w.st.saves.restored.clone().unwrap().1.unwrap();
            assert!(batch.starts_with("Settings restored for"), "{batch}");
            // Then it is saved.
            put(&valley.join("saves/slot.dat"), b"the save");
            w.back_up(id, Kind::AfterPlay);
            assert!(mark(&w).is_some() && w.page(id).backed_up(), "{files:?} {from_before}");
            assert!(!w.st.backed_up_games()[0].only_settings());
        }
    }
}

/// The save looks like settings by its name, and is gone while the log beside it goes on growing: the last
/// backup with the save stays, whether the list names the save or the player added its folder.
#[test]
fn the_limits_keep_a_save_that_looks_like_settings() {
    for own in [false, true] {
        let mut w = world(&["<winDocuments>/Maker/Valley", "<winDocuments>/Maker/Valley/GameSettings.ini"]);
        w.st.config.save_backups.set_keep_rule(crate::saves::rules::Keep::Last(2));
        let p = w.home.join("Games/shared");
        prefix(&p, "player");
        let documents = p.join("drive_c/users/player/Documents");
        let valley = documents.join(if own { "Elsewhere" } else { "Maker/Valley" });
        let save = valley.join(if own { "AppConfig.ini" } else { "GameSettings.ini" });
        put(&save, &[b's'; 20_000]);
        put(&valley.join("Player.log"), &[b'0'; 40_000]);
        let id = w.game(&p, None);
        if own {
            w.st.add_own_save_folder(id, valley.clone());
        }
        w.back_up(id, Kind::AfterPlay);
        let real = w.st.latest_backup(id).unwrap().path;
        fs::remove_file(&save).unwrap();
        for i in 1..6 {
            put(&valley.join("Player.log"), &[b'0' + i; 40_000]);
            w.back_up(id, Kind::AfterPlay);
        }
        assert!(real.exists(), "own folder: {own}");
        assert_eq!(w.st.backups_of(id).len(), 3, "own folder: {own}");
    }
}

/// A game whose real save looks like settings is backed up: where the list names such a file, where
/// only its ending does, and in a folder the player added.
#[test]
fn a_save_that_looks_like_settings_is_still_a_save() {
    let folder = "<winDocuments>/Maker/Valley";
    for (path, file, own) in [
        ("<winDocuments>/Maker/Valley/config.cfg", "config.cfg", false),
        ("<winDocuments>/Maker/Valley/*.ini", "GameSettings.ini", false),
        (folder, "progress.ini", false),
        ("<winDocuments>/Elsewhere", "AppConfig.ini", true),
    ] {
        let mut w = world(&[path]);
        w.st.config.save_backups.show_mark = true;
        let p = w.home.join("Games/shared");
        prefix(&p, "player");
        let valley = p.join("drive_c/users/player/Documents/Maker/Valley");
        put(&valley.join(file), b"the save");
        let id = w.game(&p, None);
        if own {
            w.st.add_own_save_folder(id, valley.clone());
        }
        w.back_up(id, Kind::AfterPlay);
        assert!(w.page(id).backed_up(), "{path} {file}: {:?}", w.st.save_status(id));
        if own {
            // (Its mark waits until something says that these are saves.)
            w.st.folder_is_right(id, valley);
        }
        assert!(mark_of(&w.st.saves, &w.st.config.save_backups, w.st.library.get(id).unwrap()).is_some(), "{file}");
        assert!(!w.st.latest_backup(id).unwrap().settings, "{file}");
    }
}

/// Folders the list doesn't name, taken from a game's own prefix: one that the player left out since
/// is not written to by a restore of an earlier backup, and the question says so. The others are.
#[test]
fn a_guessed_folder_that_was_left_out_is_not_restored() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let steam = w.home.join(".local/share/Steam/steamapps");
    let p = steam.join("compatdata/4343/pfx");
    prefix(&p, "steamuser");
    let roaming = p.join("drive_c/users/steamuser/AppData/Roaming");
    let (game, tool) = (roaming.join("Unlisted Tale/slot.sav"), roaming.join("Some Tool/data.bin"));
    put(&game, b"the save");
    put(&tool, b"the tool's");
    let mut g = ScannedGame::new(Source::Steam, "4343", "Unlisted Tale");
    g.launch = Some(LaunchSpec::Steam { appid: 4343 });
    library(&mut w, vec![g]);
    let id = id_of(&w, "4343");
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap();
    assert_eq!(b.files, 2);
    w.st.leave_out_save_folder(id, tool.parent().unwrap().to_path_buf());
    settle(&mut w.st);
    put(&game, b"spoiled");
    put(&tool, b"used since");
    w.st.count_newer(id, &b.path);
    settle(&mut w.st);
    let note = w.st.left_note(id, &b.path).unwrap();
    assert!(note.contains("Some Tool won't be put back") && !note.contains("Unlisted Tale"), "{note}");
    let said = w.restore(id, b.path).unwrap();
    assert!(said.contains("you left that folder out"), "{said}");
    assert_eq!((fs::read(&game).unwrap(), fs::read(&tool).unwrap()), (b"the save".to_vec(), b"used since".to_vec()));
}

/// Saves in a folder named for the game's number in a store, in a prefix others share: backed up,
/// put back once lost, and where the game runs now; the other games' beside them stay as they are.
#[test]
fn saves_in_a_folder_named_for_the_games_number_are_backed_up_and_restored() {
    let mut w = world(&["<root>/savegames/<storeUserId>/77123"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/other"));
    prefix(&old, "player");
    prefix(&new, "steamuser");
    let store = old.join(ROAMING).join("Some Store");
    put(&store.join("77123/remote/slot0.dat"), b"the save");
    put(&store.join("88123/remote/slot0.dat"), b"another game's");
    let id = w.game(&old, None);
    w.back_up(id, Kind::AfterPlay);
    assert!(w.page(id).backed_up());
    let b = w.st.latest_backup(id).unwrap();
    assert_eq!(b.files, 1);
    fs::remove_dir_all(store.join("77123")).unwrap();
    put(&store.join("88123/remote/slot0.dat"), b"played on");
    w.restore(id, b.path.clone()).unwrap();
    assert_eq!(fs::read(store.join("77123/remote/slot0.dat")).unwrap(), b"the save");
    assert_eq!(fs::read(store.join("88123/remote/slot0.dat")).unwrap(), b"played on");
    let id = w.game(&new, None);
    w.restore(id, b.path.clone()).unwrap();
    let there = new.join("drive_c/users/steamuser/AppData/Roaming/Some Store");
    assert_eq!(fs::read(there.join("77123/remote/slot0.dat")).unwrap(), b"the save");
    assert!(!there.join("88123").exists());
    w.page(id);
    assert!(w.st.page_saves(id).unwrap().by_number, "said on the page, as it may be wrong");
    // It isn't the game's after all: left out, an earlier backup doesn't write there either.
    put(&there.join("77123/remote/slot0.dat"), b"something else's");
    w.st.leave_out_save_folder(id, there.join("77123"));
    settle(&mut w.st);
    w.st.count_newer(id, &b.path);
    settle(&mut w.st);
    assert!(w.st.left_note(id, &b.path).unwrap().contains("won't be put back"), "said before");
    let said = w.restore(id, b.path.clone()).unwrap_err();
    assert!(said.contains("you left that folder out"), "{said}");
    assert_eq!(fs::read(there.join("77123/remote/slot0.dat")).unwrap(), b"something else's");
    w.st.include_save_folder(id, &there.join("77123"));
    settle(&mut w.st);
    // The library has the game twice: whose the folder is can't be told.
    let mut g = ScannedGame::new(Source::Desktop, "valley-2.desktop", "Made-Up Valley!");
    g.launch = Some(LaunchSpec::Command { program: "true".into(), args: vec![], cwd: None, env: vec![] });
    let mut db = crate::db::Db::open(&w.st.paths.db_file()).unwrap();
    let first = w.st.library.get(id).unwrap().launch.clone();
    let mut again = ScannedGame::new(Source::Desktop, "valley.desktop", "Made-up Valley");
    again.launch = first;
    db.merge_scan(&[again, g], &[Source::Desktop]).unwrap();
    w.st.reload_library();
    assert_eq!(w.st.library.games.len(), 2);
    w.st.look_again(id);
    settle(&mut w.st);
    assert!(!w.st.save_status(id).unwrap().backed_up(), "{:?}", w.st.save_status(id));
    assert_eq!(w.st.page_saves(id).unwrap().passed.len(), 1);
    let said = w.restore(id, b.path.clone()).unwrap_err();
    assert!(said.contains("twice") && said.contains("Add that folder"), "{said}");
    // Told which, it goes there.
    w.st.add_own_save_folder(id, there.join("77123"));
    settle(&mut w.st);
    w.restore(id, b.path).unwrap();
    assert_eq!(fs::read(there.join("77123/remote/slot0.dat")).unwrap(), b"the save");
}

/// The library's games again, by their id in their source.
fn library(w: &mut World, games: Vec<ScannedGame>) {
    let mut sources: Vec<Source> = games.iter().map(|g| g.source).collect();
    sources.dedup();
    let mut db = crate::db::Db::open(&w.st.paths.db_file()).unwrap();
    db.merge_scan(&games, &sources).unwrap();
    w.st.reload_library();
}

/// "Made-up Valley" from no store, in the Wine prefix `p` (none: a Linux one).
fn valley(id: &str, p: Option<&Path>) -> ScannedGame {
    let mut g = ScannedGame::new(Source::Desktop, id, "Made-up Valley");
    let env = p.map(|p| ("WINEPREFIX".into(), p.to_string_lossy().into_owned())).into_iter().collect();
    g.launch = Some(LaunchSpec::Command { program: "true".into(), args: vec![], cwd: None, env });
    g
}

fn id_of(w: &World, id: &str) -> GameId {
    w.st.library.games.iter().find(|g| g.source_id == id).unwrap().id
}

/// What the game's page shows, opened anew.
fn folders(w: &mut World, id: GameId) -> Vec<PathBuf> {
    w.st.saves.page_view = None;
    w.page(id);
    w.st.page_saves(id).unwrap().folders.iter().map(|f| f.path.clone()).collect()
}

/// The library has a game's Windows version and its native one: each keeps to its own saves, once
/// the native one's are in a backup of its own.
#[test]
fn a_windows_copy_leaves_the_linux_copys_saves_to_it() {
    let mut w = world(&["<winAppData>/MadeUpValley", "<xdgData>/MadeUpValley"]);
    let list = w.st.paths.cache_dir.join("save-backups/manifest.json");
    let mut data: Data = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    data.games[0].files[1].when[0].os = Some("linux".into());
    put(&list, &serde_json::to_vec(&data).unwrap());
    let p = w.home.join("Games/valley");
    prefix(&p, "player");
    let windows = p.join(ROAMING).join("MadeUpValley");
    let linux = w.home.join(".local/share/MadeUpValley");
    put(&windows.join("slot.sav"), b"windows");
    put(&linux.join("slot.sav"), b"linux");
    library(&mut w, vec![valley("wine", Some(&p))]);
    let id = id_of(&w, "wine");
    let both = vec![linux.clone(), windows.clone()];
    assert_eq!(folders(&mut w, id), both, "no other copy: a wrong guess loses nothing");
    w.back_up(id, Kind::Manual);
    let earlier = w.st.latest_backup(id).unwrap().path;

    library(&mut w, vec![valley("wine", Some(&p)), valley("native", None)]);
    let (id, native) = (id_of(&w, "wine"), id_of(&w, "native"));
    assert_eq!(folders(&mut w, id), both, "nobody else backs them up yet");
    w.back_up(native, Kind::Manual);
    assert_eq!(folders(&mut w, id), std::slice::from_ref(&windows));
    assert_eq!(w.st.page_saves(id).unwrap().theirs.len(), 1);
    assert_eq!(folders(&mut w, native), std::slice::from_ref(&linux));
    // An earlier backup has them too: they stay as they are, and that is said.
    put(&windows.join("slot.sav"), b"spoiled");
    put(&linux.join("slot.sav"), b"played on");
    let said = w.restore(id, earlier.clone()).unwrap();
    assert!(said.contains("the Linux version"), "{said}");
    assert_eq!(fs::read(windows.join("slot.sav")).unwrap(), b"windows");
    assert_eq!(fs::read(linux.join("slot.sav")).unwrap(), b"played on");
    // The native one is backed up only by hand, or that folder left out there: as before.
    w.st.set_game_when(native, Some(crate::saves::rules::When::ByHand));
    assert_eq!(folders(&mut w, id), both);
    w.st.set_game_when(native, None);
    assert_eq!(folders(&mut w, id), [windows]);
    w.st.leave_out_save_folder(native, linux.clone());
    settle(&mut w.st);
    assert_eq!(folders(&mut w, id), both);
    w.restore(id, earlier).unwrap();
    assert_eq!(fs::read(linux.join("slot.sav")).unwrap(), b"linux");
}

/// A copy from no store doesn't take Steam's own folder of the same game in the library.
#[test]
fn a_copy_from_no_store_leaves_steams_folder_to_the_steam_copy() {
    let mut w = world(&["<winAppData>/MadeUpValley", "<root>/userdata/<storeUserId>/4242/remote"]);
    let list = w.st.paths.cache_dir.join("save-backups/manifest.json");
    let mut data: Data = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    data.games[0].steam = vec![4242];
    data.games[0].files[1].when = vec![When { os: None, store: Some("steam".into()) }];
    put(&list, &serde_json::to_vec(&data).unwrap());
    let steam = w.home.join(".local/share/Steam");
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    let remote = steam.join("userdata/77/4242/remote");
    put(&remote.join("slot.sav"), b"steam's");
    let p = w.home.join("Games/valley");
    prefix(&p, "player");
    let own = p.join(ROAMING).join("MadeUpValley");
    put(&own.join("slot.sav"), b"this copy's");
    library(&mut w, vec![valley("wine", Some(&p))]);
    let id = id_of(&w, "wine");
    assert_eq!(folders(&mut w, id), [remote.clone(), own.clone()], "it may really save there");
    w.back_up(id, Kind::Manual);
    let earlier = w.st.latest_backup(id).unwrap().path;
    // Steam's cloud keeps them.
    let mut g = ScannedGame::new(Source::Steam, "4242", "Made-up Valley");
    g.launch = Some(LaunchSpec::Steam { appid: 4242 });
    library(&mut w, vec![valley("wine", Some(&p)), g]);
    let id = id_of(&w, "wine");
    assert_eq!(folders(&mut w, id), std::slice::from_ref(&own));
    put(&remote.join("slot.sav"), b"played on");
    let said = w.restore(id, earlier).unwrap();
    assert!(said.contains("the Steam version"), "{said}");
    assert_eq!(fs::read(remote.join("slot.sav")).unwrap(), b"played on");
    let steams = id_of(&w, "4242");
    assert_eq!(folders(&mut w, steams), [remote]);
}

/// Two people's Steam accounts on this computer: one backup has the saves of both, and every
/// question before a restore says so.
#[test]
fn a_backup_of_two_steam_accounts_says_so_before_a_restore() {
    let mut w = world(&["<winAppData>/MadeUpValley"]);
    let steam = w.home.join(".local/share/Steam");
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    let mut g = ScannedGame::new(Source::Steam, "4242", "Made-up Valley");
    g.launch = Some(LaunchSpec::Steam { appid: 4242 });
    let mut db = crate::db::Db::open(&w.st.paths.db_file()).unwrap();
    db.merge_scan(&[g], &[Source::Steam]).unwrap();
    w.st.reload_library();
    let id = w.st.library.games.iter().find(|g| g.source_id == "4242").unwrap().id;
    let slot = |user: &str| steam.join("userdata").join(user).join("4242/remote/slot.sav");
    put(&slot("77"), b"one player's");
    w.back_up(id, Kind::Manual);
    let one = w.st.latest_backup(id).unwrap().path;
    assert_eq!((w.st.accounts_note(id, &one), w.st.accounts_notes(&w.st.lists(&[id]))), (None, None));
    put(&slot("88"), b"another's");
    w.back_up(id, Kind::Manual);
    let both = w.st.latest_backup(id).unwrap().path;
    assert_ne!(one, both);
    assert!(w.st.accounts_note(id, &both).unwrap().contains("2 Steam accounts"));
    assert!(w.st.accounts_notes(&w.st.lists(&[id])).unwrap().starts_with("Made-up Valley: "));
}

/// A folder the player added is in the prefix the game used before: the same folder in its new
/// prefix is backed up with it, and each goes back to its own place.
#[test]
fn an_added_folder_is_followed_to_a_new_prefix() {
    let mut w = world(&["<winDocuments>/Elsewhere"]);
    let (old, new) = (w.home.join("Games/shared"), w.home.join("Games/valley"));
    prefix(&old, "player");
    prefix(&new, "player");
    let own = old.join(ROAMING).join("Hidden/Valley");
    let there = new.join(ROAMING).join("Hidden/Valley");
    put(&own.join("slot.sav"), b"before");
    let id = w.game(&old, None);
    w.st.add_own_save_folder(id, own.clone());
    settle(&mut w.st);
    w.back_up(id, Kind::AfterPlay);
    let first = w.st.latest_backup(id).unwrap().path;
    assert!(w.page(id).backed_up());

    // Moved, and played there.
    let id = w.game(&new, None);
    put(&there.join("slot.sav"), b"played on");
    put(&new.join(ROAMING).join("Other/slot.sav"), b"another game's");
    assert!(matches!(w.page(id), SaveStatus::Changed { .. }), "{:?}", w.page(id));
    let v = w.st.page_saves(id).unwrap();
    assert_eq!(v.folders.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), [own.clone(), there.clone()]);
    assert_eq!(v.own_before, std::slice::from_ref(&own));
    w.back_up(id, Kind::AfterPlay);
    assert!(w.page(id).backed_up());
    let both = w.st.latest_backup(id).unwrap().path;
    assert_ne!(both, first);
    for f in [&own, &there] {
        put(&f.join("slot.sav"), b"spoiled");
    }
    w.restore(id, both.clone()).unwrap();
    assert_eq!(fs::read(own.join("slot.sav")).unwrap(), b"before");
    assert_eq!(fs::read(there.join("slot.sav")).unwrap(), b"played on");
    // The one from before the move goes where the game saves now.
    w.restore(id, first).unwrap();
    assert_eq!(fs::read(there.join("slot.sav")).unwrap(), b"before");
    // Left out like any folder found.
    w.st.leave_out_save_folder(id, there.clone());
    settle(&mut w.st);
    let v = w.st.page_saves(id).unwrap();
    assert_eq!(v.folders.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), std::slice::from_ref(&own));
    for f in [&own, &there] {
        put(&f.join("slot.sav"), b"since");
    }
    assert!(w.restore(id, both).unwrap().contains("you left that folder out"));
    assert_eq!(fs::read(own.join("slot.sav")).unwrap(), b"before");
    assert_eq!(fs::read(there.join("slot.sav")).unwrap(), b"since");
}

/// Lutris games on one computer, numbered as they are given, all in one prefix.
fn lutris_pc(names: &[&str], prefix_dir: &str, user: &str) -> (World, PathBuf) {
    let mut w = world(&[]);
    let entry = |n: &&str| Entry {
        name: n.to_string(),
        files: vec![FileEntry {
            path: format!("<winAppData>/{}", n.replace(':', "")),
            tags: vec!["save".into()],
            when: vec![When { os: Some("windows".into()), store: None }],
        }],
        ..Default::default()
    };
    let mut games: Vec<Entry> = names.iter().map(entry).collect();
    games.sort_by(|a, b| a.name.cmp(&b.name));
    let list = Data { games, ..Default::default() };
    put(&w.st.paths.cache_dir.join("save-backups/manifest.json"), &serde_json::to_vec(&list).unwrap());
    let p = w.home.join(prefix_dir);
    prefix(&p, user);
    let game = |(i, name): (usize, &&str)| {
        let mut g = ScannedGame::new(Source::Lutris, (i + 1).to_string(), *name);
        g.launch = Some(LaunchSpec::Command {
            program: "wine".into(),
            args: vec!["game.exe".into()],
            cwd: None,
            env: vec![("WINEPREFIX".into(), p.to_string_lossy().into_owned())],
        });
        g
    };
    let games: Vec<ScannedGame> = names.iter().enumerate().map(game).collect();
    let mut db = crate::db::Db::open(&w.st.paths.db_file()).unwrap();
    db.merge_scan(&games, &[Source::Lutris]).unwrap();
    w.st.reload_library();
    settle(&mut w.st);
    (w, p.join("drive_c/users").join(user).join("AppData/Roaming"))
}

/// The whole journey to a new computer: only the backup folder comes along, the games are added to
/// Lutris in the reverse order (nearly every number was another game's), the home, prefix and Wine
/// user are others, and there are no saves. Nothing is asked, and each game gets its own back.
#[test]
fn a_new_computer_with_reversed_numbers_gets_every_game_its_own_saves() {
    let names = ["Made-up Knight", "Made-up Knight: Second Song", "Quiet Harbour", "Tower of Tests", "Valley Farm"];
    let at = |roaming: &Path, n: &str| roaming.join(n.replace(':', "")).join("slot.sav");
    let (mut old, roaming) = lutris_pc(&names, "Games/all", "player");
    names.iter().for_each(|n| put(&at(&roaming, n), n.as_bytes()));
    let ids: Vec<GameId> = old.st.library.games.iter().map(|g| g.id).collect();
    old.st.back_up_as(&ids, Kind::Manual, true);
    settle(&mut old.st);

    let reversed: Vec<&str> = names.iter().rev().copied().collect();
    let (mut new, roaming) = lutris_pc(&reversed, "Spiele/wine", "newperson");
    let from = old.st.config.save_backups.folder.clone().unwrap();
    let to = new.st.config.save_backups.folder.clone().unwrap();
    for (p, data) in files(&from) {
        put(&to.join(p.strip_prefix(&from).unwrap()), &data);
    }
    new.st.count_saves();
    settle(&mut new.st);
    settle(&mut new.st);
    for n in names {
        let id = new.st.library.games.iter().find(|g| g.name == n).unwrap().id;
        let asked: Vec<_> = new.st.number_asks(id).into_iter().filter(|a| !a.answered).collect();
        assert!(asked.is_empty(), "{n}: {asked:?}");
        let its: Vec<String> = new.st.backups_of(id).iter().map(|b| b.launcher_name().to_string()).collect();
        assert_eq!(its, [n], "only its own");
        let said = new.page(id);
        assert!(matches!(said, SaveStatus::InBackups { .. }), "{n}: {said:?}");
        let backup = new.st.latest_backup(id).unwrap().path;
        new.restore(id, backup).unwrap();
        assert_eq!(fs::read(at(&roaming, n)).unwrap(), n.as_bytes());
    }
    assert_eq!(files(&roaming).len(), names.len(), "and nothing else");
}

impl World {
    /// Minecraft instances of a launcher, by folder: each a game of its name, and no other.
    pub fn instances(&mut self, folders: &[(&str, &Path)]) -> Vec<GameId> {
        let of = |(name, dir): &(&str, &Path)| {
            let id = format!("prism:{}", dir.file_name().unwrap().to_string_lossy());
            let mut g = ScannedGame::new(Source::Minecraft, id, *name);
            g.install_dir = Some(dir.to_path_buf());
            g
        };
        let games: Vec<ScannedGame> = folders.iter().map(of).collect();
        let mut db = crate::db::Db::open(&self.st.paths.db_file()).unwrap();
        db.merge_scan(&games, &[Source::Minecraft]).unwrap();
        self.st.reload_library();
        settle(&mut self.st);
        folders.iter().map(|(n, _)| self.st.library.games.iter().find(|g| g.name == *n).unwrap().id).collect()
    }
}

/// An instance with worlds in both of its game folders: each goes back to its own. With one of the
/// folders gone it can't be told how to put both in the other.
#[test]
fn worlds_of_both_game_folders_go_back_to_their_own() {
    let mut w = world(&[]);
    let inst = w.home.join("PrismLauncher/instances/Pretend");
    put(&inst.join("instance.cfg"), b"[General]");
    let levels = [".minecraft", "minecraft"].map(|d| inst.join(d).join("saves/My World/level.dat"));
    let texts: [&[u8]; 2] = [b"one", b"the other"];
    levels.iter().zip(texts).for_each(|(l, t)| put(l, t));
    let id = w.instances(&[("Minecraft: Pretend", &inst)])[0];
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap().path;
    levels.iter().for_each(|l| put(l, b"played on"));
    w.restore(id, b.clone()).unwrap();
    levels.iter().zip(texts).for_each(|(l, t)| assert_eq!(fs::read(l).unwrap(), t, "{l:?}"));
    // The worlds are gone, the game folders are there.
    for d in [".minecraft", "minecraft"] {
        fs::remove_dir_all(inst.join(d).join("saves")).unwrap();
    }
    w.restore(id, b.clone()).unwrap();
    levels.iter().zip(texts).for_each(|(l, t)| assert_eq!(fs::read(l).unwrap(), t, "{l:?}"));
    fs::remove_dir_all(inst.join("minecraft")).unwrap();
    assert!(w.restore(id, b).unwrap_err().contains("two different sets of saves"));
    assert!(!inst.join("minecraft").exists());
}

/// An instance made again, with the other game folder: its worlds go where it reads them. Before, it
/// says that it has no worlds yet, on its page and in the list of what is left out.
#[test]
fn worlds_go_back_to_the_folder_the_instance_uses() {
    let mut w = world(&[]);
    let inst = w.home.join("PrismLauncher/instances/Pretend");
    put(&inst.join("instance.cfg"), b"[General]");
    let level = inst.join(".minecraft/saves/My World/level.dat");
    put(&level, b"world");
    let id = w.instances(&[("Minecraft: Pretend", &inst)])[0];
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap().path;
    fs::remove_dir_all(inst.join(".minecraft")).unwrap();
    put(&inst.join("minecraft/options.txt"), b"fov:70");
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(inst.join("minecraft/saves/My World/level.dat")).unwrap(), b"world");
    assert!(!inst.join(".minecraft").exists(), "the launcher would use that one then");

    let empty = ["Empty", "Bare"].map(|n| w.home.join("PrismLauncher/instances").join(n));
    empty.iter().for_each(|d| put(&d.join("minecraft/options.txt"), b"fov:70"));
    let ids = w.instances(&[("Minecraft: Empty", &empty[0]), ("Minecraft: Bare", &empty[1])]);
    assert_eq!(w.page(ids[0]), SaveStatus::NoWorlds);
    w.st.back_up_all_saves();
    settle(&mut w.st);
    let left = &w.st.saves.last_all.as_ref().unwrap().left;
    assert_eq!(left.iter().map(|(_, _, o)| LeftOut::of(o)).collect::<Vec<_>>(), [LeftOut::NoWorlds; 2]);
}

/// "Made-up Valley" as Lutris has it now: its folder for the game, the program and the Wine prefix.
fn in_lutris(w: &mut World, directory: &Path, exe: &Path, p: &Path) -> GameId {
    let data = w.home.join(".local/share/lutris");
    fs::create_dir_all(&data).unwrap();
    let _ = fs::remove_file(data.join("pga.db"));
    let c = rusqlite::Connection::open(data.join("pga.db")).unwrap();
    c.execute_batch("CREATE TABLE games (id INTEGER PRIMARY KEY, directory TEXT, configpath TEXT, runner TEXT)")
        .unwrap();
    c.execute("INSERT INTO games VALUES (1, ?1, 'valley-1', 'wine')", [directory.to_str().unwrap()]).unwrap();
    let yml = format!("game:\n  exe: {}\n  prefix: {}\n", exe.display(), p.display());
    put(&data.join("games/valley-1.yml"), yml.as_bytes());
    put(exe, b"the program");
    let mut g = ScannedGame::new(Source::Lutris, "1", "Made-up Valley");
    g.install_dir = Some(directory.to_path_buf());
    library(w, vec![g]);
    id_of(w, "1")
}

/// Where Lutris has the game, which saves in `Save` in its own folder.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    /// The game's own folder in Lutris' folder for it ("": the same one).
    game: &'static str,
    /// The program's in the game's own.
    program: &'static str,
    /// The prefix in Lutris' folder ("": the same one). None: elsewhere.
    prefix: Option<&'static str>,
}

fn layouts() -> Vec<Layout> {
    let mut out = vec![];
    for program in ["", "bin", "Client"] {
        for game in ["", "Valley", "Program"] {
            for prefix in [None, Some("prefix"), Some("")] {
                out.push(Layout { game, program, prefix });
            }
        }
        // An installer's: the prefix is Lutris' folder, and the game on its drive.
        out.push(Layout { game: "drive_c/GOG Games/Valley", program, prefix: Some("") });
    }
    out
}

/// The game in Lutris with that layout, Lutris' folder for it `directory`: (the game, its save).
fn laid_out(w: &mut World, l: Layout, directory: &Path) -> (GameId, PathBuf) {
    let game = directory.join(l.game);
    let p = l.prefix.map_or(directory.with_file_name("wine"), |p| directory.join(p));
    prefix(&p, "player");
    put(&game.join("valley.dll"), b"the game's");
    (in_lutris(w, directory, &game.join(l.program).join("valley.exe"), &p), game.join("Save/slot.sav"))
}

/// A list that names the game's own folder, or doesn't.
fn listing(named: bool) -> World {
    let w = world(&["<base>/Save"]);
    let list = w.st.paths.cache_dir.join("save-backups/manifest.json");
    let mut data: Data = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    data.games[0].install_dirs = if named { vec!["Valley".into()] } else { vec![] };
    put(&list, &serde_json::to_vec(&data).unwrap());
    w
}

/// Wherever Lutris' folder for a game, its program and its prefix are, its saves are found in its own folder and
/// go back there on the same computer, and on another one, with each other layout; or the restore is refused
/// because more than one folder could be meant. Never into another one.
#[test]
fn a_lutris_games_saves_go_to_its_own_folder_whatever_is_in_lutris_folder() {
    let (mut restored, mut refused, mut wrong) = (0, vec![], vec![]);
    // (With the program further in on the prefix's drive, the game's own folder isn't known.)
    let unknown = |l: &Layout| l.game.starts_with("drive_c") && l.program == "Client";
    for (n, from) in layouts().into_iter().enumerate().filter(|(_, l)| !unknown(l)) {
        for named in [true, false] {
            let mut w = listing(named);
            let old = w.home.join("Games/Valley");
            let (id, save) = laid_out(&mut w, from, &old);
            put(&save, b"the save");
            assert_eq!(folders(&mut w, id), [save.parent().unwrap()], "{named} {from:?}");
            w.back_up(id, Kind::Manual);
            let b = w.st.latest_backup(id).unwrap().path;
            fs::remove_dir_all(save.parent().unwrap()).unwrap();
            if let Err(why) = w.restore(id, b.clone()) {
                // (The program further in, and nothing there says whose folder the saves are in.)
                assert!(from.program == "Client" && why.contains("save once"), "here: {named} {from:?}: {why}");
                put(&save, b"a new game");
                w.restore(id, b.clone()).unwrap_or_else(|why| panic!("here: {named} {from:?}: {why}"));
            }
            assert_eq!(fs::read(&save).unwrap(), b"the save", "here: {named} {from:?}");
            fs::remove_dir_all(w.home.join("Games")).unwrap();

            // Another computer, its folder for the game with the same name or another one.
            // (A third of all, and each with itself.)
            for (m, to) in layouts().into_iter().enumerate() {
                if from != to && (n + m + usize::from(named)) % 3 != 0 {
                    continue;
                }
                let games = w.home.join(format!("New {m}"));
                let same_name = (n + m) % 2 == 0 || from == to;
                let (id, save) = laid_out(&mut w, to, &games.join(if same_name { "Valley" } else { "Lib" }));
                let case = format!("{named} {same_name} {from:?} -> {to:?}");
                let before = files(&games);
                let said = w.restore(id, b.clone());
                let mut now = files(&games);
                match said {
                    Err(why) => {
                        let unsure = why.contains("can't tell where") && why.contains("Add folder");
                        assert!(unsure && now == before, "{case}: {why}");
                        refused.push((from, to, same_name));
                        // Played here once, or the folder added: it goes there.
                        put(&save, b"a new game");
                        let added = unknown(&to).then(|| save.parent().unwrap().to_path_buf());
                        if let Some(d) = &added {
                            assert!(!why.contains("save once"), "{case}: {why}");
                            w.st.add_own_save_folder(id, d.clone());
                            settle(&mut w.st);
                        }
                        w.restore(id, b.clone()).unwrap_or_else(|why| panic!("{case}: {why}"));
                        assert_eq!(fs::read(&save).unwrap(), b"the save", "{case}");
                        if let Some(d) = added {
                            w.st.remove_own_save_folder(id, &d);
                            settle(&mut w.st);
                        }
                    }
                    Ok(_) if now.remove(&save).as_deref() == Some(&b"the save"[..]) && now == before => restored += 1,
                    Ok(_) => wrong.push(case),
                }
                fs::remove_dir_all(&games).unwrap();
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong, {restored} right, {} refused:\n{}",
        wrong.len(),
        refused.len(),
        wrong.join("\n")
    );
    // Known for sure: the same layout and names, and where only one folder can be the game's.
    // (Never with the program further in: then nothing says whose folder the saves are in.)
    let clear = |from: &Layout, to: &Layout| {
        let one = to.game.is_empty() || to.game.starts_with("drive_c");
        to.program != "Client" && (one || from == to && to.game != "Program")
    };
    let must: Vec<_> = refused.iter().filter(|(from, to, _)| clear(from, to)).collect();
    assert!(must.is_empty(), "{restored} right, {} refused, and these needn't be: {must:#?}", refused.len());
}

/// Lutris' folder and the game's on the new computer, what else is in Lutris' folder, and the prefix there or not.
struct Odd {
    list: &'static [&'static str],
    /// The save on the old computer below `Games/Valley`, and where it belongs below the new Lutris' folder.
    from: &'static str,
    to: &'static str,
    /// The new Lutris' folder, below the home folder.
    lutris: &'static str,
    exe: &'static str,
    /// Files there already.
    there: &'static [&'static str],
    /// It is clear without the player, so not to be refused.
    clear: bool,
}

/// What a restore to another computer must not be led astray by: the same path as before, a stray file or folder in
/// Lutris' folder, saves right in the game's folder, a second place in the list. Each save goes where the game looks
/// or the restore is refused, and then both ways out that it names lead to the right place.
#[test]
fn a_refused_lutris_restore_works_after_playing_once_or_adding_the_folder() {
    const SAVE: &[&str] = &["<base>/Save"];
    const RIGHT_IN: &[&str] = &["<base>/*.sav"];
    const TWO: &[&str] = &["<base>/*.sav", "<base>/Save/*.sav"];
    const PAIR: &[&str] = &["<base>/Save", "<base>/Valley/Save"];
    const UNREAL: &[&str] = &["<base>/ValleyGame/Saved/SaveGames"];
    let odd = |list, from, to, lutris, exe, there, clear| Odd { list, from, to, lutris, exe, there, clear };
    let mut rows = vec![
        // One of the list's two places, the old game further in: with another save there and without.
        odd(TWO, "Valley/Save/slot.sav", "Save/slot.sav", "New/Lib", "x.exe", &["other.sav"], true),
        odd(TWO, "Valley/Save/slot.sav", "Save/slot.sav", "New/Lib", "x.exe", &[], true),
        // Two that the list spells out.
        odd(
            &["<base>/Save", "<base>/Valley/Save"],
            "Game/Valley/Save/slot.sav",
            "Save/slot.sav",
            "New/Lib",
            "x.exe",
            &[],
            false,
        ),
        // An Unreal game: the folder with its program is there, the one for the saves not yet.
        odd(
            UNREAL,
            "ValleyGame/Saved/SaveGames/slot.sav",
            "ValleyGame/Saved/SaveGames/slot.sav",
            "New/Other",
            "ValleyGame/Binaries/Win64/x.exe",
            &["ValleyGame/Content/a.pak"],
            true,
        ),
        // The same look, but the game is in a folder of that name.
        odd(
            &["<base>/Valley/Save"],
            "Valley/Save/slot.sav",
            "Valley/Valley/Save/slot.sav",
            "New/Other",
            "Valley/bin/x.exe",
            &["Valley/a.pak"],
            false,
        ),
        odd(
            &["<base>/Valley/Save"],
            "Valley/Save/slot.sav",
            "Valley/Valley/Save/slot.sav",
            "New/Other",
            "Valley/x.exe",
            &["Valley/a.pak"],
            false,
        ),
        // The game's own files in Lutris' folder, its program in a folder there.
        odd(SAVE, "Save/slot.sav", "Save/slot.sav", "New/Valley", "Client/x.exe", &["engine.dll"], false),
        odd(SAVE, "Save/slot.sav", "Save/slot.sav", "Games/Valley", "Client/x.exe", &["engine.dll"], false),
        odd(SAVE, "Save/slot.sav", "Save/slot.sav", "New/Lib", "Client/x.exe", &["data.pak"], false),
        odd(RIGHT_IN, "slot.sav", "slot.sav", "New/Lib", "Client/x.exe", &["data.pak"], false),
    ];
    // Two that the list spells out, in folders inside each other: the same layout in another folder of Lutris', and
    // others.
    rows.push(odd(PAIR, "Valley/Save/slot.sav", "Valley/Save/slot.sav", "New/Lib", "Valley/x.exe", &[], false));
    rows.push(odd(PAIR, "Valley/Save/slot.sav", "Game/Save/slot.sav", "New/Valley", "Game/x.exe", &[], false));
    rows.push(odd(PAIR, "Valley/Save/slot.sav", "Valley/Save/slot.sav", "New/Lib", "Valley/Client/x.exe", &[], false));
    rows.push(odd(PAIR, "Valley/Save/slot.sav", "Valley/Save/slot.sav", "New/Lib", "Valley/bin/x.exe", &[], false));
    // The game was further in and isn't now, or the other way round.
    for lutris in ["Games/Valley", "New/Valley", "New/Lib"] {
        rows.push(odd(PAIR, "Valley/Save/slot.sav", "Save/slot.sav", lutris, "x.exe", &[], false));
        rows.push(odd(PAIR, "Valley/Save/slot.sav", "Save/slot.sav", lutris, "bin/x.exe", &[], false));
        rows.push(odd(PAIR, "Save/slot.sav", "Valley/Save/slot.sav", lutris, "Valley/x.exe", &[], false));
        rows.push(odd(PAIR, "Save/slot.sav", "Valley/Save/slot.sav", lutris, "Valley/bin/x.exe", &[], false));
        rows.push(odd(PAIR, "Save/slot.sav", "Game/Save/slot.sav", lutris, "Game/x.exe", &[], false));
        // The game had its own `Valley`, and is in a folder of that name now: the backup is the same as that of a game
        // that was in such a folder, so it can't be told.
        rows.push(odd(PAIR, "Valley/Save/slot.sav", "Valley/Valley/Save/slot.sav", lutris, "Valley/x.exe", &[], false));
        // The same place in the game's folder: its first folder is there, or the other one's isn't.
        rows.push(odd(PAIR, "Valley/Save/slot.sav", "Valley/Save/slot.sav", lutris, "x.exe", &["Valley/a.pak"], true));
        rows.push(odd(PAIR, "Save/slot.sav", "Save/slot.sav", lutris, "x.exe", &[], true));
    }
    // The program in a folder for programs.
    rows.push(odd(SAVE, "Save/slot.sav", "Save/slot.sav", "New/Valley", "bin/x.exe", &["setup.exe"], true));
    // Its old place is in the folder it saves in now.
    rows.push(odd(RIGHT_IN, "Valley/slot.sav", "slot.sav", "Games/Valley", "Client/x.exe", &[], false));
    for lutris in ["Games/Valley", "New/Valley", "New/Lib"] {
        for there in
            [&[][..], &["readme.txt"], &["creation_sync_guard"], &["Extras/map.txt"], &["setup.exe", "d3d9.dll"]]
        {
            for (exe, save, right_in) in [
                ("Valley/x.exe", "Valley/Save/slot.sav", "Valley/slot.sav"),
                ("Game/x.exe", "Game/Save/slot.sav", "Game/slot.sav"),
                ("Game/Client/x.exe", "Game/Save/slot.sav", "Game/slot.sav"),
            ] {
                rows.push(odd(SAVE, "Save/slot.sav", save, lutris, exe, there, false));
                rows.push(odd(RIGHT_IN, "slot.sav", right_in, lutris, exe, there, false));
            }
        }
    }
    let mut wrong = vec![];
    for r in &rows {
        for p in [None, Some("prefix"), Some("")] {
            let case = format!(
                "{:?} {} -> {}: {} with {}, {:?}, prefix {p:?}",
                r.list, r.from, r.lutris, r.to, r.exe, r.there
            );
            let mut w = world(r.list);
            let set = |w: &mut World, lutris: &Path, exe: &str| {
                let p = p.map_or(lutris.with_file_name("wine"), |p| lutris.join(p));
                prefix(&p, "player");
                in_lutris(w, lutris, &lutris.join(exe), &p)
            };
            // The old computer: the program in the folder that the list starts from.
            let old = w.home.join("Games/Valley");
            let further = r.list.len() == 2 || r.list == RIGHT_IN;
            let of_list =
                ["Valley/Save/", "Game/Valley/", "Valley/slot"].iter().find(|b| r.from.starts_with(**b) && further);
            let exe = of_list.map_or("x.exe".to_string(), |b| format!("{}/x.exe", b.split('/').next().unwrap()));
            let id = set(&mut w, &old, &exe);
            // (With the prefix in Lutris' folder itself, the backup names the place from the prefix.)
            let clear = r.clear && !(r.list == PAIR && p == Some(""));
            put(&old.join(r.from), b"the save");
            w.back_up(id, Kind::Manual);
            let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;

            for way in ["at once", "played", "added"] {
                for d in ["Games", "New"] {
                    let _ = fs::remove_dir_all(w.home.join(d));
                }
                let new = w.home.join(r.lutris);
                let id = set(&mut w, &new, r.exe);
                r.there.iter().for_each(|f| put(&new.join(f), b"there"));
                let to = new.join(r.to);
                match way {
                    "played" => put(&to, b"a new game"),
                    "added" => {
                        fs::create_dir_all(to.parent().unwrap()).unwrap();
                        w.st.add_own_save_folder(id, to.parent().unwrap().into());
                        settle(&mut w.st);
                    }
                    _ => {}
                }
                let mut wanted = files(&new);
                let before = wanted.clone();
                wanted.insert(to, b"the save".to_vec());
                let said = w.restore(id, b.clone());
                let now = files(&new);
                match said {
                    Ok(_) if now == wanted => {}
                    Err(_) if way == "at once" && !clear && now == before => {}
                    Err(why) => wrong.push(format!("{way}, {case}: {why}")),
                    Ok(_) => {
                        let new: Vec<_> =
                            now.iter().filter(|(k, v)| before.get(*k) != Some(v)).map(|(k, _)| k).collect();
                        wrong.push(format!("{way}, {case}: went to {new:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {} wrong:\n{}", wrong.len(), rows.len() * 9, wrong.join("\n"));
}

/// The player added the folder above the game's after the backup, and the game is where it was: its saves are too.
#[test]
fn a_folder_added_above_a_lutris_game_doesnt_move_its_saves() {
    let mut w = world(&["<base>/*.sav"]);
    let lutris = w.home.join("Games/Valley");
    let p = w.home.join("Games/wine");
    prefix(&p, "player");
    let id = in_lutris(&mut w, &lutris, &lutris.join("Valley/x.exe"), &p);
    let save = lutris.join("Valley/slot.sav");
    put(&save, b"the save");
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap().path;
    w.st.add_own_save_folder(id, lutris.clone());
    settle(&mut w.st);
    fs::remove_file(&save).unwrap();
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(&save).unwrap(), b"the save");
    assert!(!lutris.join("slot.sav").exists());
}

/// The player added the whole folder of a game that moved one folder up, or down: that doesn't say where in it the
/// saves go, so never to the old place in it. The folder that the message names does.
#[test]
fn a_lutris_games_whole_folder_added_doesnt_bring_back_the_old_place() {
    let mut wrong = vec![];
    for (old_exe, from, exe, to) in [
        ("Valley/x.exe", "Valley/Save/slot.sav", "Client/x.exe", "Save/slot.sav"),
        ("Valley/Client/x.exe", "Valley/Save/slot.sav", "Client/x.exe", "Save/slot.sav"),
        ("Valley/x.exe", "Valley/Save/slot.sav", "x.exe", "Save/slot.sav"),
        ("Valley/x.exe", "Valley/Save/slot.sav", "bin/x.exe", "Save/slot.sav"),
        ("x.exe", "Save/slot.sav", "Valley/x.exe", "Valley/Save/slot.sav"),
        ("x.exe", "Save/slot.sav", "bin/x.exe", "Save/slot.sav"),
    ] {
        for p in ["Games/wine", "Games/Valley", "Games/Valley/prefix"] {
            let case = format!("{from} -> {to} with {exe}, prefix {p}");
            let mut w = world(&["<base>/Save"]);
            let lutris = w.home.join("Games/Valley");
            let p = w.home.join(p);
            prefix(&p, "player");
            let id = in_lutris(&mut w, &lutris, &lutris.join(old_exe), &p);
            put(&lutris.join(from), b"the save");
            w.back_up(id, Kind::Manual);
            let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
            fs::remove_dir_all(w.home.join("Games")).unwrap();
            prefix(&p, "player");
            let id = in_lutris(&mut w, &lutris, &lutris.join(exe), &p);
            w.st.add_own_save_folder(id, lutris.clone());
            settle(&mut w.st);
            let to = lutris.join(to);
            if w.restore(id, b.clone()).is_err() {
                fs::create_dir_all(to.parent().unwrap()).unwrap();
                w.st.add_own_save_folder(id, to.parent().unwrap().into());
                settle(&mut w.st);
                if let Err(why) = w.restore(id, b) {
                    wrong.push(format!("{case}: {why}"));
                    continue;
                }
            }
            let went: Vec<_> = files(&lutris).into_iter().filter(|(_, v)| v == b"the save").map(|(f, _)| f).collect();
            if went != [to] {
                wrong.push(format!("{case}: went to {went:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The player added the game's whole folder, and the list has a place right in it: that says which folder is the
/// game's, and the saves go where they go in it without that.
#[test]
fn a_whole_folder_with_a_listed_place_right_in_it_says_only_which_folder() {
    let mut wrong = vec![];
    for (list, save) in [
        (&["<base>/*.sav", "<base>/Save/*.sav"][..], "Save/slot.sav"),
        (&["<base>/*.sav", "<base>/Save/*.sav"], "slot.sav"),
        (&["<base>/*.sav"], "slot.sav"),
    ] {
        for exe in ["x.exe", "bin/x.exe", "Client/x.exe"] {
            for from in ["", "Valley"] {
                for (new, p) in [("New/Lib", "New/wine"), ("New/Lib", "New/Lib/prefix"), ("Games/Valley", "Games/wine")]
                {
                    let case = format!("{list:?} {from}/{save} -> {new}/{save} with {exe}, prefix {p}");
                    let mut w = world(list);
                    let old = w.home.join("Games/Valley");
                    let oldp = w.home.join("Games/wine");
                    prefix(&oldp, "player");
                    let id = in_lutris(&mut w, &old, &old.join(from).join("x.exe"), &oldp);
                    put(&old.join(from).join(save), b"the save");
                    w.back_up(id, Kind::Manual);
                    let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
                    fs::remove_dir_all(w.home.join("Games")).unwrap();
                    let (new, p) = (w.home.join(new), w.home.join(p));
                    prefix(&p, "player");
                    let id = in_lutris(&mut w, &new, &new.join(exe), &p);
                    fs::create_dir_all(&new).unwrap();
                    w.st.add_own_save_folder(id, new.clone());
                    settle(&mut w.st);
                    let said = w.restore(id, b);
                    let went: Vec<_> =
                        files(&new).into_iter().filter(|(_, v)| v == b"the save").map(|(f, _)| f).collect();
                    if said.is_err() || went != [new.join(save)] {
                        wrong.push(format!("{case}: {said:?} {went:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The player added the game's whole folder, or Lutris' for it, and the list spells out two places in it: the saves go
/// to the right one or nowhere, and then saving once, or adding the save folder too, brings them there.
#[test]
fn a_whole_folder_with_two_spelled_out_places_never_misplaces_a_save() {
    const OLD: [(&str, &str); 4] = [("", "Save"), ("", "Valley/Save"), ("Valley", "Save"), ("Valley", "Valley/Save")];
    let (mut wrong, mut cases) = (vec![], 0);
    for (game, save) in OLD {
        for (new, now, exe, p) in [
            ("New/Lib", "", "x.exe", "New/wine"),
            ("New/Lib", "", "bin/x.exe", "New/Lib/prefix"),
            ("New/Valley", "", "x.exe", "New/Valley"),
            ("Games/Valley", "", "x.exe", "Games/wine"),
            ("New/Lib", "Valley", "x.exe", "New/wine"),
            ("New/Lib", "Valley", "bin/x.exe", "New/Lib"),
            ("New/Lib", "Game", "x.exe", "New/Lib/prefix"),
            ("Games/Valley", "Valley", "x.exe", "Games/wine"),
            ("New/Lib", "Valley", "Client/x.exe", "New/wine"),
        ] {
            for (added, ships, way) in [("game", false, "played"), ("game", true, "added"), ("lutris", true, "played")]
                .into_iter()
                .chain([("game", true, "played"), ("lutris", false, "added"), ("game", false, "added")])
            {
                // (A game with such a folder of its own, and the old one was in one of that name: it may be either.)
                if ships && (game, save, now) == ("Valley", "Save", "") {
                    continue;
                }
                cases += 1;
                let case =
                    format!("{game}/{save} -> {new}/{now} with {exe}, prefix {p}, {added} added, {ships}, {way}");
                let mut w = world(&["<base>/Save", "<base>/Valley/Save"]);
                let (old, oldp) = (w.home.join("Games/Valley"), w.home.join("Games/wine"));
                prefix(&oldp, "player");
                let id = in_lutris(&mut w, &old, &old.join(game).join("x.exe"), &oldp);
                put(&old.join(game).join(save).join("slot.sav"), b"the save");
                w.back_up(id, Kind::Manual);
                let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
                fs::remove_dir_all(w.home.join("Games")).unwrap();
                let (lutris, p) = (w.home.join(new), w.home.join(p));
                prefix(&p, "player");
                let at = lutris.join(now);
                let id = in_lutris(&mut w, &lutris, &at.join(exe), &p);
                fs::create_dir_all(&at).unwrap();
                // (The game comes with the longer one's first folder, or not yet.)
                if ships {
                    put(&at.join("Valley/a.pak"), b"the game's");
                }
                w.st.add_own_save_folder(id, if added == "game" { at.clone() } else { lutris.clone() });
                settle(&mut w.st);
                let to = at.join(save).join("slot.sav");
                let went = |w: &World| -> Vec<PathBuf> {
                    files(&w.home).into_iter().filter(|(_, v)| v == b"the save").map(|(f, _)| f).collect()
                };
                if w.restore(id, b.clone()).is_err() {
                    if !went(&w).is_empty() {
                        wrong.push(format!("{case}: refused, and put in {:?}", went(&w)));
                    }
                    put(&to, b"a new game");
                    if way == "added" {
                        w.st.add_own_save_folder(id, to.parent().unwrap().into());
                        settle(&mut w.st);
                    }
                    if let Err(why) = w.restore(id, b) {
                        wrong.push(format!("{case}: again {why}"));
                        continue;
                    }
                }
                if went(&w) != [to] {
                    wrong.push(format!("{case}: went to {:?}", went(&w)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {cases} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The game's folders have other capitals here than in the backup, and the list has the same file right in the game's
/// folder too: after saving once, or adding the folder, the saves go to the folder that is there, and the page finds
/// them.
#[test]
fn a_lutris_save_folder_with_other_capitals_is_the_same_one() {
    let mut wrong = vec![];
    for list in [
        &["<base>/SAVE DIR/SCORES.DAT", "<base>/SCORES.DAT"][..],
        &["<base>/DATA/SAVE DIR/SCORES.DAT", "<base>/SCORES.DAT"],
        &["<base>/SAVE DIR", "<base>/DATA/SAVE DIR"],
        &["<base>/SAVE DIR"],
    ] {
        for (new, now, exe, p) in [
            ("New/Lib", "", "x.exe", "New/wine"),
            ("New/Lib", "", "x.exe", "New/Lib"),
            ("New/Lib", "drive_c/Other/Game", "x.exe", "New/Lib"),
            ("New/Lib", "drive_c/Other/Game", "bin/x.exe", "New/Lib"),
            ("New/Lib", "Game", "x.exe", "New/Lib/prefix"),
        ] {
            for was in ["", "drive_c/Games/Game"] {
                for way in ["played", "added", "folder only"] {
                    let case = format!("{list:?} {was} -> {new}/{now} with {exe}, prefix {p}, {way}");
                    let mut w = world(list);
                    let at = |rel: &str| list[0][7..].replace("/SCORES.DAT", "").replace("SAVE DIR", rel);
                    let old = w.home.join("Games/Lib");
                    let oldp = if was.is_empty() { w.home.join("Games/wine") } else { old.clone() };
                    prefix(&oldp, "player");
                    let id = in_lutris(&mut w, &old, &old.join(was).join("x.exe"), &oldp);
                    put(&old.join(was).join(at("save dir")).join("scores.dat"), b"the save");
                    w.back_up(id, Kind::Manual);
                    let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
                    fs::remove_dir_all(w.home.join("Games")).unwrap();
                    let (lutris, p) = (w.home.join(new), w.home.join(p));
                    prefix(&p, "player");
                    let game = lutris.join(now);
                    let id = in_lutris(&mut w, &lutris, &game.join(exe), &p);
                    let dir = game.join(at("SAVE DIR"));
                    fs::create_dir_all(&dir).unwrap();
                    let _ = w.restore(id, b.clone()).map(|_| fs::remove_file(dir.join("scores.dat")));
                    match way {
                        "played" => put(&dir.join("SCORES.DAT"), b"a new game"),
                        "added" => {
                            w.st.add_own_save_folder(id, dir.clone());
                            settle(&mut w.st);
                        }
                        _ => {}
                    }
                    let said = w.restore(id, b);
                    let went: Vec<_> = files(&w.home).into_iter().filter(|(_, v)| v == b"the save").collect();
                    let good = went.len() == 1 && went[0].0.parent() == Some(&dir);
                    if way == "folder only" && said.is_err() && went.is_empty() {
                        continue;
                    }
                    let seen = folders(&mut w, id);
                    if said.is_err() || !good || !seen.iter().any(|d| dir.starts_with(d)) {
                        let went: Vec<_> = went.iter().map(|(f, _)| f).collect();
                        wrong.push(format!("{case}: went to {went:?}, seen {seen:?}: {said:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The game and its saves are where they were, in both of the list's places, and only its Wine prefix is another one,
/// not made yet. The backup has one of the two, in other capitals than the list: it never goes over the other one.
#[test]
fn a_set_of_saves_never_goes_over_the_other_while_its_own_folder_is_there() {
    for windows in [true, false] {
        for (its, other) in [("data/hd/SAVES", "saves"), ("SAVES", "Data/HD/saves"), ("Saves", "data/hd/SAVES")] {
            for made in [false, true] {
                let case = format!("{its}, the other in {other}, windows {windows}, prefix made {made}");
                let mut w = world(&["<base>/saves", "<base>/Data/HD/saves"]);
                let (game, old, new) = (w.home.join("Games/Lib"), w.home.join("wine/old"), w.home.join("wine/new"));
                prefix(&old, "player");
                let id = in_lutris(&mut w, &game, &game.join("x.exe"), &old);
                w.st.library.update(id, |g| g.platform = windows.then(|| "windows".into()));
                put(&game.join(its).join("slot.sav"), b"its own");
                w.back_up(id, Kind::Manual);
                let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
                put(&game.join(its).join("slot.sav"), b"played on");
                put(&game.join(other).join("slot.sav"), b"the other");
                fs::remove_dir_all(&old).unwrap();
                if made {
                    prefix(&new, "player");
                }
                let id = in_lutris(&mut w, &game, &game.join("x.exe"), &new);
                w.st.library.update(id, |g| g.platform = windows.then(|| "windows".into()));
                let said = w.restore(id, b.clone());
                let now = |d: &str| fs::read(game.join(d).join("slot.sav")).unwrap();
                assert_eq!(now(other), b"the other", "{case}: {said:?}");
                assert_eq!(now(its), if said.is_ok() { &b"its own"[..] } else { b"played on" }, "{case}: {said:?}");
                // (The other place may be the game's by now: it asks for the one it saves in.)
                if let Err(why) = said {
                    assert!(why.contains("the folder it saves in to its Save folders and choices"), "{case}: {why}");
                    w.st.add_own_save_folder(id, game.join(its));
                    settle(&mut w.st);
                    w.restore(id, b).unwrap_or_else(|why| panic!("{case}: again {why}"));
                    let now = |d: &str| fs::read(game.join(d).join("slot.sav")).unwrap();
                    assert_eq!((now(its), now(other)), (b"its own".to_vec(), b"the other".to_vec()), "{case}");
                }
            }
        }
    }
}

/// A backup has saves of both of the list's places in the folder of a game in Lutris, and Lutris' folder has the game
/// further in now, or has the same places from something else: each set goes to its own place, or nothing is written.
#[test]
fn two_sets_of_saves_stay_apart_in_a_folder_further_in() {
    let mut wrong = vec![];
    for long in ["Valley/Save", "data/Save"] {
        // (The game in Lutris' folder then and now, the saves there now, and those right in Lutris' folder.)
        for (was, new, is, there, outer) in [
            ("Valley", "New/Lib", "Valley", 1, 1),
            ("Valley", "Games/Lib", "Valley", 1, 1),
            ("", "Games/Lib", "Valley", 1, 1),
            ("", "New/Lib", "Valley", 1, 3),
            ("Valley", "Games/Lib", "Valley/Valley", 0, 0),
            ("Valley", "Games/Lib", "Valley/Valley", 1, 0),
            ("Valley", "New/Lib", "Valley/Valley", 0, 0),
            ("Valley", "New/Lib", "Valley/Valley", 1, 0),
            ("Valley", "Games/Lib", "Valley/Valley", 0, 4),
            ("Valley", "Games/Lib", "Valley", 0, 0),
            ("Valley", "Games/Lib", "Valley", 1, 0),
        ] {
            let case = format!("{long}: Games/Lib/{was} -> {new}/{is}, {there} there, {outer} in Lutris' folder");
            let mut w = world(&["<base>/Save", &format!("<base>/{long}")]);
            let (old, p) = (w.home.join("Games/Lib"), w.home.join("wine"));
            prefix(&p, "player");
            let id = in_lutris(&mut w, &old, &old.join(was).join("x.exe"), &p);
            put(&old.join(was).join("Save/slot.sav"), b"short");
            put(&old.join(was).join(long).join("slot.sav"), b"long");
            w.back_up(id, Kind::Manual);
            let b = w.st.latest_backup(id).unwrap().path;
            fs::remove_dir_all(&old).unwrap();
            let (lutris, game) = (w.home.join(new), w.home.join(new).join(is));
            for (dir, which) in [(&lutris, outer), (&game, there)] {
                for (_, d) in ["Save", long].iter().enumerate().filter(|(i, _)| which >> i & 1 == 1) {
                    put(&dir.join(d).join("slot.sav"), b"another");
                }
            }
            if outer == 4 {
                put(&old.join(was).join("Save/slot.sav"), b"left over");
            }
            let id = in_lutris(&mut w, &lutris, &game.join("x.exe"), &p);
            let before = files(&w.home);
            let said = w.restore(id, b);
            let now = files(&w.home);
            let set = |d: &str| now.get(&game.join(d).join("slot.sav")).map(Vec::as_slice);
            let good = match &said {
                Ok(_) => set("Save") == Some(b"short") && set(long) == Some(b"long"),
                Err(why) => {
                    let by_hand = why.contains("by hand") && why.contains("files/0") && why.contains("files/1");
                    now == before && by_hand && outer + usize::from(was != is) > 0
                }
            };
            if !good {
                wrong.push(format!("{case}: {said:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The backup's own folder is still in Lutris' folder and has saves, and the game is in another one there now. The
/// saves go back to it while the game has none elsewhere, and else where the player says. What a refusal asks for
/// helps.
#[test]
fn a_left_over_save_folder_is_told_from_the_games_own() {
    let mut wrong = vec![];
    for (list, place) in [("<base>/Save", "Save"), ("<base>/*.sav", ""), ("<base>/*/Save", "Any/Save")] {
        for exe in ["x.exe", "bin/x.exe", "Client/x.exe"] {
            for there in [false, true] {
                for added in ["", "Games/Lib", "Games/Lib/Valley", "the save folder"] {
                    let case = format!("{list}, {exe}, saves in the new one {there}, added {added:?}");
                    let mut w = world(&[list]);
                    let (lib, p) = (w.home.join("Games/Lib"), w.home.join("wine"));
                    prefix(&p, "player");
                    let id = in_lutris(&mut w, &lib, &lib.join("x.exe"), &p);
                    let old = lib.join(place).join("slot.sav");
                    put(&old, b"the save");
                    w.back_up(id, Kind::Manual);
                    let b = w.st.latest_backup(id).unwrap().path;
                    put(&old, b"left over");
                    fs::remove_file(lib.join("x.exe")).unwrap();
                    let id = in_lutris(&mut w, &lib, &lib.join("Valley").join(exe), &p);
                    let new = lib.join("Valley").join(place);
                    if there {
                        put(&new.join("slot.sav"), b"a new game");
                    }
                    let own = if added == "the save folder" { new.clone() } else { w.home.join(added) };
                    if !added.is_empty() {
                        fs::create_dir_all(&own).unwrap();
                        w.st.add_own_save_folder(id, own.clone());
                        settle(&mut w.st);
                    }
                    let before = files(&w.home);
                    let said = w.restore(id, b);
                    let now = files(&w.home);
                    let at = |f: &PathBuf| now.get(f).is_some_and(|s| s == b"the save");
                    let good = match &said {
                        Err(why) => {
                            let add = why.contains("the folder it saves in to its Save folders and choices");
                            // (Its program is right in it, so the folder they added is the one.)
                            let clear = own == new && (!place.is_empty() || exe != "Client/x.exe");
                            // (Or that folder's files, which the backup doesn't have, say that the game was moved.)
                            let moved = added == "Games/Lib/Valley";
                            now == before && !clear && !(own == new && add) && (there || own == new || moved)
                        }
                        Ok(_) if own == new => at(&new.join("slot.sav")),
                        Ok(_) if there => at(&new.join("slot.sav")) || added.is_empty() && at(&old),
                        Ok(_) => at(&old),
                    };
                    if !good {
                        wrong.push(format!("{case}: {said:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The game's save folder is there twice, in other capitals, and one is empty: the saves never go into that one.
#[test]
fn saves_never_go_into_an_empty_folder_beside_the_games_own() {
    let mut wrong = vec![];
    for (in_wine, was) in [(false, "Games/Valley"), (true, "old/drive_c/Games/Valley")] {
        for to in ["Games/Valley", "new/drive_c/Other/Game", "New/Valley"] {
            for then in ["SAVE DIR", "save dir", "Save Dir"] {
                for (list, below) in [("<base>/SAVE DIR", ""), ("<base>/SAVE DIR/*/P", "one/P")] {
                    let case = format!("{was} -> {to}, {then}, {list}, Lutris {}", !in_wine);
                    let mut w = world(&[list]);
                    let (old, p, new) = (w.home.join("old"), w.home.join("new"), w.home.join(to));
                    prefix(&old, "player");
                    let game = |w: &mut World, at: &Path, p: &Path| {
                        put(&at.join("x.exe"), b"the program");
                        if in_wine { w.game(p, Some(at)) } else { in_lutris(w, at, &at.join("x.exe"), p) }
                    };
                    let first = w.home.join(was);
                    let id = game(&mut w, &first, &old);
                    put(&w.home.join(was).join(then).join(below).join("slot.sav"), b"the save");
                    w.back_up(id, Kind::Manual);
                    let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
                    fs::remove_dir_all(w.home.join(was)).unwrap();
                    prefix(&p, "player");
                    let id = game(&mut w, &new, &p);
                    put(&new.join("SAVE DIR").join(below).join("slot.sav"), b"a new game");
                    fs::create_dir_all(new.join("Save Dir")).unwrap();
                    let before = files(&w.home);
                    let said = w.restore(id, b);
                    let now = files(&w.home);
                    let own = now.get(&new.join("SAVE DIR").join(below).join("slot.sav"));
                    let good = if said.is_ok() { own.is_some_and(|s| s == b"the save") } else { now == before };
                    if !good {
                        wrong.push(format!("{case}: {said:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// Wine's Documents was a link to the home folder's. A Windows game's saves from there go to its prefix's Documents,
/// whatever else the list has with that name, and wait for the prefix when it isn't there yet.
#[test]
fn saves_from_documents_go_to_the_prefix() {
    let docs = "<winDocuments>/Made-up/Valley/users";
    let mut wrong = vec![];
    // (The home folder's is in the list too, for Linux.)
    for list in [&[docs, "<base>/users"][..], &[docs], &[docs, "<home>/Documents/Made-up/Valley/users"]] {
        // (On the old computer the folder may have had another name.)
        for (its, docs) in [("USERS", "Documents"), ("users", "Documents"), ("users", "Dokumente")] {
            for (app, now) in [
                (true, "there"),
                (true, "linked"),
                (true, "not made"),
                (true, "without a user"),
                (false, "there"),
                (false, "not made"),
                (false, "without a user"),
            ] {
                let case = format!("{list:?}, {docs}, {its}, in Lutris {app}, prefix {now}");
                let mut w = world(list);
                let (game, p, new) = (w.home.join("Games/Valley"), w.home.join("wine"), w.home.join("new"));
                put(&game.join("x.exe"), b"the program");
                let link = |to: PathBuf, p: &Path| {
                    prefix(p, "player");
                    let its = p.join("drive_c/users/player/Documents");
                    fs::remove_dir(&its).unwrap();
                    std::os::unix::fs::symlink(to, its).unwrap();
                };
                fs::create_dir_all(w.home.join("Documents")).unwrap();
                fs::create_dir_all(w.home.join(docs)).unwrap();
                let dirs = w.home.join(".config/user-dirs.dirs");
                put(&dirs, format!("XDG_DOCUMENTS_DIR=\"$HOME/{docs}\"\n").as_bytes());
                link(w.home.join(docs), &p);
                let set = |w: &mut World, p: &Path| {
                    if app { in_lutris(w, &game, &game.join("x.exe"), p) } else { w.game(p, Some(&game)) }
                };
                let id = set(&mut w, &p);
                put(&w.home.join(docs).join("mADE-UP/vALLEY").join(its).join("one.sav"), b"the save");
                w.back_up(id, Kind::Manual);
                let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
                fs::remove_dir_all(&p).unwrap();
                fs::remove_dir_all(w.home.join(docs).join("mADE-UP")).unwrap();
                fs::remove_file(&dirs).unwrap();
                match now {
                    "there" => prefix(&new, "player"),
                    "linked" => link(w.home.join("Documents"), &new),
                    // (Another game's files are in it.)
                    "without a user" => put(&new.join("drive_c/Games/Other/x.exe"), b"another program"),
                    _ => {}
                }
                let id = set(&mut w, &new);
                let before = files(&w.home);
                let mut said = w.restore(id, b.clone());
                if ["not made", "without a user"].contains(&now) {
                    if files(&w.home) != before
                        || !said.as_ref().is_err_and(|e| e.contains("tart the game once") || e.contains("tart it once"))
                    {
                        wrong.push(format!("{case}: {said:?}"));
                        continue;
                    }
                    // (Nor is it asked whether they go to the home folder's.)
                    w.st.look_for_offers(&[id]);
                    settle(&mut w.st);
                    if w.st.saves.offers.take().and_then(|o| o.found).is_some_and(|f| !f.is_empty()) {
                        wrong.push(format!("{case}: asks about a folder"));
                    }
                    prefix(&new, "player");
                    said = w.restore(id, b);
                }
                let all = files(&w.home);
                let went: Vec<&PathBuf> = all.iter().filter(|(_, s)| *s == b"the save").map(|f| f.0).collect();
                let to = if now == "linked" { &w.home } else { &new.join("drive_c/users/player") };
                if said.is_err() || went.len() != 1 || !went[0].starts_with(to.join("Documents")) {
                    wrong.push(format!("{case}: {said:?}, in {went:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// What isn't of the prefix's Documents: a Linux game's saves in the home folder's, a folder there that the player
/// added, and a game that was installed in there.
#[test]
fn other_saves_in_documents_go_where_they_did() {
    // A Linux game.
    let mut w = world(&["<home>/Documents/Valley/save"]);
    let list = w.st.paths.cache_dir.join("save-backups/manifest.json");
    fs::write(&list, fs::read_to_string(&list).unwrap().replace("\"windows\"", "\"linux\"")).unwrap();
    let game = w.home.join("Games/Valley");
    put(&game.join("valley"), b"the program");
    let mut g = ScannedGame::new(Source::Desktop, "valley.desktop", "Made-up Valley");
    g.install_dir = Some(game.clone());
    g.platform = Some("linux".into());
    crate::db::Db::open(&w.st.paths.db_file()).unwrap().merge_scan(&[g], &[Source::Desktop]).unwrap();
    w.st.reload_library();
    let id = w.st.library.games.iter().find(|g| g.name == "Made-up Valley").unwrap().id;
    let save = w.home.join("Documents/Valley/save/one.sav");
    put(&save, b"the save");
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap().path;
    fs::remove_dir_all(w.home.join("Documents")).unwrap();
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(&save).unwrap(), b"the save");

    // The player's own folder there, and no prefix yet.
    let mut w = world(&["<winDocuments>/Elsewhere"]);
    let (game, p) = (w.home.join("Games/Valley"), w.home.join("wine"));
    let id = in_lutris(&mut w, &game, &game.join("x.exe"), &p);
    let own = w.home.join("Documents/My Valley");
    put(&own.join("one.sav"), b"the save");
    w.st.add_own_save_folder(id, own.clone());
    settle(&mut w.st);
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap().path;
    fs::remove_file(own.join("one.sav")).unwrap();
    w.restore(id, b).unwrap();
    assert_eq!(fs::read(own.join("one.sav")).unwrap(), b"the save");

    // The game was in there.
    for app in [true, false] {
        for made in [true, false] {
            let mut w = world(&["<base>/save"]);
            let (old, new, p) = (w.home.join("Documents/Games/X"), w.home.join("Games/X"), w.home.join("wine"));
            prefix(&p, "player");
            let set = |w: &mut World, at: &Path| {
                put(&at.join("x.exe"), b"the program");
                if app { in_lutris(w, at, &at.join("x.exe"), &p) } else { w.game(&p, Some(at)) }
            };
            let id = set(&mut w, &old);
            put(&old.join("save/one.sav"), b"the save");
            w.back_up(id, Kind::Manual);
            let b = w.st.latest_backup(id).unwrap().path;
            fs::remove_dir_all(w.home.join("Documents")).unwrap();
            fs::remove_dir_all(&p).unwrap();
            if made {
                prefix(&p, "player");
            }
            // (And another Windows user.)
            if made {
                fs::create_dir_all(p.join("drive_c/users/other/Documents")).unwrap();
            }
            let id = set(&mut w, &new);
            let mut said = w.restore(id, b.clone());
            if !made && said.is_err() {
                prefix(&p, "player");
                said = w.restore(id, b);
            }
            let save = fs::read(new.join("save/one.sav"));
            assert!(save.is_ok_and(|s| s == b"the save"), "in Lutris {app}, prefix made {made}: {said:?}");
        }
    }
}

/// The game is in another folder of Lutris' now, and its saves are still in the one before, which fits two of the
/// list's places. While nothing else has saves, they go back to where they are.
#[test]
fn saves_go_back_to_the_folder_they_are_in() {
    for list in [["<base>/Save/*.sav", "<base>/*.sav"], ["<base>/*.sav", "<base>/Save"]] {
        let mut w = world(&list);
        let (lib, p) = (w.home.join("Games/Lib"), w.home.join("wine"));
        prefix(&p, "player");
        let id = in_lutris(&mut w, &lib, &lib.join("Old/x.exe"), &p);
        let save = lib.join("Old/Save/slot.sav");
        put(&save, b"the save");
        w.back_up(id, Kind::Manual);
        let b = w.st.latest_backup(id).unwrap().path;
        put(&save, b"played on");
        fs::remove_file(lib.join("Old/x.exe")).unwrap();
        let id = in_lutris(&mut w, &lib, &lib.join("Valley/x.exe"), &p);
        let said = w.restore(id, b);
        assert_eq!(fs::read(&save).unwrap(), b"the save", "{list:?}: {said:?}");
        assert_eq!(files(&lib).values().filter(|s| *s == b"the save").count(), 1, "{list:?}: {said:?}");
    }
}

/// A game with thousands of saves, here and in the backup, is restored in a moment.
#[test]
fn thousands_of_saves_are_placed_quickly() {
    let mut w = world(&["<base>/SAVE DIR/*.sav", "<base>/*.sav"]);
    let (old, new) = (w.home.join("old"), w.home.join("new"));
    prefix(&old, "player");
    let was = old.join("drive_c/Games/Valley");
    let id = in_lutris(&mut w, &was, &was.join("x.exe"), &old);
    (0..4000).for_each(|i| put(&was.join(format!("save dir/{i}.sav")), b"the save"));
    w.back_up(id, Kind::Manual);
    let b = w.st.latest_backup(id).unwrap().path;
    prefix(&new, "player");
    let game = new.join("drive_c/Other/Game");
    let id = in_lutris(&mut w, &game, &game.join("x.exe"), &new);
    (0..4000).for_each(|i| put(&game.join(format!("SAVE DIR/n{i}.sav")), b"a new game"));
    let idx = crate::saves::archive::read_index(&b).unwrap();
    let g = w.st.game_info(w.st.library.get(id).unwrap());
    let env = crate::saves::find::Env::detect(&w.home, vec![], vec![]);
    let started = std::time::Instant::now();
    let list: Data =
        serde_json::from_slice(&fs::read(w.st.paths.cache_dir.join("save-backups/manifest.json")).unwrap()).unwrap();
    let to = crate::saves::aim::aim(&g, &env, Some(&crate::saves::manifest::Manifest::new(list)), &idx).roots;
    println!("placed in {:?}", started.elapsed());
    assert!(to.is_ok_and(|r| Path::new(&r[0].path) == game.join("SAVE DIR")));
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
}

/// A backup with several of the places that the list spells out in the game's folder shows which folder that was. So
/// each goes to its own place at once, as long as only one folder here can be the game's.
#[test]
fn saves_from_several_listed_places_show_what_the_games_folder_was() {
    let lists: [(&[&str], &[&str]); 3] = [
        (&["<base>/x64/s/Saves/W*", "<base>/x86/s/Saves/W*", "<base>/s/Saves/W*"], &["x64/s/Saves", "x86/s/Saves"]),
        (
            &[
                "<base>/config/a.ini",
                "<base>/config/top",
                "<base>/saves",
                "<base>/D/HD/config/top",
                "<base>/D/HD/saves",
            ],
            &["config/top", "saves", "D/HD/config/top", "D/HD/saves"],
        ),
        (&["<base>/Save", "<base>/Full/Save"], &["Save", "Full/Save"]),
    ];
    let mut wrong = vec![];
    for (list, sets) in lists {
        // (Lutris' folder for the game and its program there, and the prefix: before, and now. None: the same PC, and
        // the saves are gone.)
        for (was, now) in [
            (("Games/Lib/drive_c/GOG Games/Valley", "Games/Lib"), None),
            (("Games/Valley", "wine/old"), None),
            (("Games/Valley", "wine/old"), Some(("wine/all/drive_c/GOG Games/Valley", "wine/all"))),
            (("Games/Lib/drive_c/GOG Games/Valley", "Games/Lib"), Some(("New/drive_c/Games/Valley copy", "New"))),
            (("Games/Lib/drive_c/GOG Games/Valley", "Games/Lib"), Some(("New/Valley", "wine/new"))),
        ] {
            for there in 0..1usize << sets.len() {
                let case = format!("{sets:?} {was:?} -> {now:?}, {there:b} there");
                let mut w = world(list);
                let (old, oldp) = (w.home.join(was.0), w.home.join(was.1));
                prefix(&oldp, "player");
                let id = in_lutris(&mut w, &old, &old.join("x.exe"), &oldp);
                for (i, d) in sets.iter().enumerate() {
                    put(&old.join(d).join("W1.sav"), format!("save {i}").as_bytes());
                }
                if list[0].contains("a.ini") {
                    put(&old.join("config/a.ini"), b"a setting");
                }
                w.back_up(id, Kind::Manual);
                let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
                let (new, id) = match now {
                    None => {
                        sets.iter().for_each(|d| fs::remove_dir_all(old.join(d)).unwrap());
                        (old, id)
                    }
                    Some((new, p)) => {
                        fs::remove_dir_all(w.home.join("Games")).unwrap();
                        let (new, p) = (w.home.join(new), w.home.join(p));
                        prefix(&p, "player");
                        let id = in_lutris(&mut w, &new, &new.join("x.exe"), &p);
                        (new, id)
                    }
                };
                for (_, d) in sets.iter().enumerate().filter(|(i, _)| there >> i & 1 == 1) {
                    put(&new.join(d).join("W1.sav"), b"a new game");
                }
                let said = w.restore(id, b);
                let all = |(i, d): (usize, &&str)| {
                    fs::read(new.join(d).join("W1.sav")).is_ok_and(|s| s == format!("save {i}").as_bytes())
                };
                if said.is_err() || !sets.iter().enumerate().all(all) {
                    wrong.push(format!("{case}: {said:?}"));
                } else if !matches!(w.page(id), SaveStatus::BackedUp { .. }) {
                    wrong.push(format!("{case}: right, but the page says {:?}", w.page(id)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// A backup with saves in both places that the list spells out in a Lutris game's folder, and the game is in another
/// layout or folder now: each set goes to its own place, or nothing is written and the message says how to do it by
/// hand. Whatever is there now, and whichever of the two folders the player added.
#[test]
fn two_sets_of_saves_never_change_places() {
    let (mut wrong, mut right, mut refused) = (vec![], 0, 0);
    for (list, long) in
        [(["<base>/Save", "<base>/Valley/Save"], "Valley/Save"), (["<base>/Save", "<base>/data/Save"], "data/Save")]
    {
        for game in ["", "Valley"] {
            for (new, now, exe, p) in [
                ("New/Lib", "", "x.exe", "New/wine"),
                ("New/Lib", "", "bin/x.exe", "New/Lib/prefix"),
                ("New/Valley", "", "x.exe", "New/Valley"),
                ("Games/Valley", "", "x.exe", "Games/wine"),
                ("Games/Valley", "", "Client/x.exe", "Games/wine"),
                ("New/Lib", "Valley", "x.exe", "New/wine"),
                ("New/Lib", "Valley", "bin/x.exe", "New/Lib"),
                ("New/Lib", "Game", "x.exe", "New/Lib/prefix"),
                ("Games/Valley", "Valley", "x.exe", "Games/wine"),
            ] {
                for (there, added) in [(0, 0), (1, 0), (2, 0), (3, 0), (0, 1), (0, 2), (0, 3), (3, 3)] {
                    let case =
                        format!("{long}: {game} -> {new}/{now} with {exe}, prefix {p}, {there} there, {added} added");
                    let mut w = world(&list);
                    let (old, oldp) = (w.home.join("Games/Valley"), w.home.join("Games/wine"));
                    prefix(&oldp, "player");
                    let id = in_lutris(&mut w, &old, &old.join(game).join("x.exe"), &oldp);
                    put(&old.join(game).join("Save/slot.sav"), b"short");
                    put(&old.join(game).join(long).join("slot.sav"), b"long");
                    w.back_up(id, Kind::Manual);
                    let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
                    fs::remove_dir_all(w.home.join("Games")).unwrap();
                    let (lutris, p) = (w.home.join(new), w.home.join(p));
                    prefix(&p, "player");
                    let at = lutris.join(now);
                    let id = in_lutris(&mut w, &lutris, &at.join(exe), &p);
                    fs::create_dir_all(at.join(long).parent().unwrap()).unwrap();
                    let both = [at.join("Save"), at.join(long)];
                    for (i, d) in both.iter().enumerate() {
                        if there >> i & 1 == 1 {
                            put(&d.join("slot.sav"), b"a new game");
                        }
                        if added >> i & 1 == 1 {
                            fs::create_dir_all(d).unwrap();
                            w.st.add_own_save_folder(id, d.clone());
                            settle(&mut w.st);
                        }
                    }
                    let before = files(&w.home);
                    let said = w.restore(id, b);
                    let now_there = files(&w.home);
                    let moved = |f: &PathBuf| now_there.get(f).map(Vec::as_slice);
                    let own = [&b"short"[..], b"long"];
                    let good = both.iter().zip(own).all(|(d, s)| moved(&d.join("slot.sav")) == Some(s))
                        && now_there.values().filter(|v| own.contains(&v.as_slice())).count() == 2;
                    match &said {
                        Ok(_) if good => right += 1,
                        // (The same layout, whatever Lutris' folder is called: it is clear.)
                        Err(why) if now_there == before && why.contains("by hand") && !why.contains("save once") => {
                            refused += 1;
                            // (What differs from the backup then isn't known.)
                            let page = w.page(id);
                            if !matches!(page, SaveStatus::Last { .. } | SaveStatus::InBackups { .. }) {
                                wrong.push(format!("{case}: refused, and the page says {page:?}"));
                            }
                            if game == now && exe != "Client/x.exe" && [0, 3].contains(&there) && added == 0 {
                                wrong.push(format!("{case}: needn't be refused: {why}"));
                            }
                        }
                        _ => wrong.push(format!("{case}: {said:?}")),
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong, {right} right, {refused} refused:\n{}", wrong.len(), wrong.join("\n"));
}

/// A game with saves in both of the list's places, one below a folder with the name of the game's: each goes back to
/// its own, on this computer and in a folder with another name, also when only one of them has saves now.
#[test]
fn saves_in_two_listed_places_of_a_lutris_game_each_go_back_to_their_own() {
    for there in [&[][..], &["Save"], &["Valley/Save"]] {
        for new in ["Games/Valley", "New/Lib"] {
            let mut w = world(&["<base>/Save", "<base>/Valley/Save"]);
            let (old, p) = (w.home.join("Games/Valley"), w.home.join("wine"));
            prefix(&p, "player");
            let id = in_lutris(&mut w, &old, &old.join("x.exe"), &p);
            put(&old.join("Save/slot.sav"), b"one");
            put(&old.join("Valley/Save/slot.sav"), b"two");
            w.back_up(id, Kind::Manual);
            let b = w.st.latest_backup(id).unwrap().path;
            fs::remove_dir_all(&old).unwrap();
            let new = w.home.join(new);
            let id = in_lutris(&mut w, &new, &new.join("x.exe"), &p);
            put(&new.join("Valley/a.pak"), b"the game's");
            there.iter().for_each(|d| put(&new.join(d).join("slot.sav"), b"a new game"));
            w.restore(id, b).unwrap_or_else(|why| panic!("{there:?} {new:?}: {why}"));
            assert_eq!(fs::read(new.join("Save/slot.sav")).unwrap(), b"one", "{there:?} {new:?}");
            assert_eq!(fs::read(new.join("Valley/Save/slot.sav")).unwrap(), b"two", "{there:?} {new:?}");
        }
    }
}

/// The list has more than one place in the game's folder, or one that a folder above the game is named like: the
/// saves go to the one they were in, also when there are others there now or the prefix isn't made yet.
#[test]
fn a_lutris_games_saves_go_to_the_place_in_its_folder_they_were_in() {
    let lists: [(&[&str], &str); 2] =
        [(&["<base>/*.sav", "<base>/cloud/*.sav"], "cloud"), (&["<base>/games"], "gAMES")];
    for (paths, folder) in lists {
        for (program, name, others, made) in [
            ("", "Lib", false, true),
            ("bin", "Lib", false, true),
            ("bin", "Valley", true, true),
            ("", "Valley", false, false),
            ("", "Lib", false, false),
        ] {
            let case = format!("{folder} {program} {name} {others} {made}");
            let mut w = world(paths);
            let at = |program| Layout { game: "", program, prefix: None };
            let old = w.home.join("Games/Valley");
            let (id, _) = laid_out(&mut w, at(""), &old);
            put(&old.join(folder).join("slot.sav"), b"the save");
            w.back_up(id, Kind::Manual);
            let b = w.st.latest_backup(id).unwrap().path;
            fs::remove_dir_all(w.home.join("Games")).unwrap();

            let new = w.home.join("New").join(name);
            let (id, _) = laid_out(&mut w, at(program), &new);
            if others {
                put(&new.join("other.sav"), b"another");
            }
            if !made {
                fs::remove_dir_all(w.home.join("New/wine")).unwrap();
            }
            let mut wanted = files(&new);
            wanted.insert(new.join(folder).join("slot.sav"), b"the save".to_vec());
            w.restore(id, b).unwrap_or_else(|why| panic!("{case}: {why}"));
            assert!(files(&new) == wanted, "{case}: {:?}", files(&new).keys());
        }
    }
}

/// The game's folder on the other computer had other capitals: a Windows game's saves go into the folder that
/// is there, also outside a Wine prefix and one the player left out; a Linux game's folder is another one.
#[test]
fn capitals_dont_matter_to_a_windows_game_wherever_it_is() {
    for (windows, from_library) in [(true, true), (true, false), (false, true)] {
        let mut w = world(&["<base>/SAVE", "<base>/save"]);
        let list = w.st.paths.cache_dir.join("save-backups/manifest.json");
        let mut data: Data = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
        data.games[0].files.iter_mut().for_each(|f| f.when.clear());
        put(&list, &serde_json::to_vec(&data).unwrap());
        let (install, p) = (w.home.join("Games/Valley"), w.home.join("Games/prefix"));
        prefix(&p, "player");
        let mut g = valley("game", windows.then_some(&*p));
        g.install_dir = Some(install.clone());
        g.platform = from_library.then(|| if windows { "windows" } else { "linux" }.into());
        library(&mut w, vec![g]);
        let id = id_of(&w, "game");
        put(&install.join("SAVE/Slot.sav"), b"the save");
        w.back_up(id, Kind::Manual);
        let b = w.st.latest_backup(id).unwrap().path;
        fs::remove_dir_all(install.join("SAVE")).unwrap();
        put(&install.join("save/slot.sav"), b"a new game");
        w.restore(id, b.clone()).unwrap();
        let mut now: Vec<PathBuf> = files(&install).into_keys().collect();
        now.sort();
        let there = install.join("save/slot.sav");
        if !windows {
            assert_eq!(now, [install.join("SAVE/Slot.sav"), there]);
            continue;
        }
        assert_eq!((now, fs::read(&there).unwrap()), (vec![there.clone()], b"the save".to_vec()));
        assert!(w.page(id).backed_up(), "{:?}", w.page(id));
        // Left out by the name it has here.
        put(&there, b"played on");
        w.st.leave_out_save_folder(id, install.join("save"));
        settle(&mut w.st);
        assert!(w.restore(id, b).unwrap_err().contains("you left that folder out"));
        assert_eq!(fs::read(&there).unwrap(), b"played on");
    }
}

/// A Lutris game was moved, its old save folder is still there, and the game has saves now in a place that the backup
/// doesn't have: nothing goes to the old folder, which may be another of its places by now, or one that it has left.
#[test]
fn a_set_of_saves_doesnt_go_to_the_old_folder_when_the_game_saves_elsewhere_now() {
    let mut wrong = vec![];
    for (list, was, now, set, saves) in [
        // (`Valley/Save` is the game's other place now.)
        (["<base>/Save", "<base>/Valley/Save"], "Valley", "", "Save", "Valley/Save"),
        (["<base>/x86/Save", "<base>/x64/Save"], "", "Valley", "x64/Save", "x86/Save"),
        (["<base>/x86/Save", "<base>/x64/Save"], "Old", "Valley", "x64/Save", "x86/Save"),
    ] {
        for (left, exe) in [(true, "x.exe"), (false, "x.exe"), (true, "bin/x.exe")] {
            let case = format!("{set} of {was:?} -> {now:?} with {exe}, left over {left}");
            let mut w = world(&list);
            let (lib, p) = (w.home.join("Games/Lib"), w.home.join("wine"));
            prefix(&p, "player");
            let id = in_lutris(&mut w, &lib, &lib.join(was).join("x.exe"), &p);
            let old = lib.join(was).join(set).join("slot.sav");
            put(&old, b"the save");
            w.back_up(id, Kind::Manual);
            let b = w.st.latest_backup(id).unwrap_or_else(|| panic!("{case}: no backup")).path;
            if left {
                put(&old, b"left over")
            } else {
                fs::remove_file(&old).unwrap()
            }
            fs::remove_file(lib.join(was).join("x.exe")).unwrap();
            let at = lib.join(now);
            let id = in_lutris(&mut w, &lib, &at.join(exe), &p);
            put(&at.join(saves).join("slot.sav"), b"a new game");
            if saves == "Valley/Save" {
                put(&at.join(set).join("slot.sav"), b"a new game");
            }
            let before = files(&w.home);
            let to = at.join(set).join("slot.sav");
            let right = |w: &World| {
                let mut all = before.clone();
                all.insert(to.clone(), b"the save".to_vec());
                files(&w.home) == all
            };
            let said = w.restore(id, b.clone());
            if said.is_err() && files(&w.home) == before {
                w.st.add_own_save_folder(id, {
                    fs::create_dir_all(to.parent().unwrap()).unwrap();
                    to.parent().unwrap().into()
                });
                settle(&mut w.st);
                let again = w.restore(id, b);
                if again.is_err() || !right(&w) {
                    wrong.push(format!("{case}: {said:?}, then {again:?}"));
                }
            } else if !right(&w) {
                wrong.push(format!("{case}: {said:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}
