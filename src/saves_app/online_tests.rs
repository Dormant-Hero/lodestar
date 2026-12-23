//! Online-only games (`saves::online`): left out of automatic backups, never of the player's own.

use super::restore_tests::{World, prefix, put, world};
use super::tests::settle;
use super::*;
use crate::model::{LaunchSpec, ScannedGame};
use crate::saves::manifest::{Data, Entry, FileEntry};
use crate::saves::rules::When;
use std::fs;

const BRAWLHALLA: u32 = 291550;
const FALL_GUYS: u32 = 1097150;
/// Not in the list, with several players only, by its details.
const ARENA: u32 = 4343;
/// … and with a single-player mode too.
const REALM: u32 = 4344;
/// In the list, with several players only.
const WORLDS: u32 = 4345;

/// Steam games, each with a file in its own prefix, and Rocket League in Lutris.
fn online() -> World {
    let mut w = world(&[]);
    let games = [
        (BRAWLHALLA, "Brawlhalla", Some("BrawlhallaAir"), &["Multiplayer"][..]),
        (FALL_GUYS, "Fall Guys", None, &["Multiplayer"]),
        (ARENA, "Made-up Arena", None, &["Multiplayer", "Co-op"]),
        (REALM, "Made-up Realm", None, &["Single player", "Multiplayer"]),
        (WORLDS, "Made-up Worlds", Some("MadeUpWorlds"), &["Co-op"]),
    ];
    let entry = |name: &str, path: String| Entry {
        name: name.into(),
        files: vec![FileEntry { path, tags: vec!["save".into()], when: vec![] }],
        ..Default::default()
    };
    let mut list = vec![entry("Rocket League", "<winDocuments>/My Games/Rocket League/TAGame/SaveData".into())];
    let mut scanned = vec![];
    for (id, name, folder, _) in &games {
        let p = w.home.join(format!(".local/share/Steam/steamapps/compatdata/{id}/pfx"));
        prefix(&p, "steamuser");
        let roaming = p.join("drive_c/users/steamuser/AppData/Roaming");
        put(&roaming.join(folder.unwrap_or(name)).join("profile.dat"), name.as_bytes());
        list.extend(folder.map(|f| entry(name, format!("<winAppData>/{f}"))));
        let mut g = ScannedGame::new(Source::Steam, id.to_string(), *name);
        g.launch = Some(LaunchSpec::Steam { appid: *id });
        scanned.push(g);
    }
    let p = w.home.join("Games/shared");
    prefix(&p, "player");
    put(&p.join("drive_c/users/player/Documents/My Games/Rocket League/TAGame/SaveData/1.save"), b"rl");
    let mut g = ScannedGame::new(Source::Lutris, "7", "Rocket League");
    g.launch = Some(LaunchSpec::Command {
        program: "wine".into(),
        args: vec!["rl.exe".into()],
        cwd: None,
        env: vec![("WINEPREFIX".into(), p.to_string_lossy().into_owned())],
    });
    scanned.push(g);
    list.sort_by(|a, b| a.name.cmp(&b.name));
    let data = Data { games: list, ..Default::default() };
    put(&w.st.paths.cache_dir.join("save-backups/manifest.json"), &serde_json::to_vec(&data).unwrap());
    let mut db = crate::db::Db::open(&w.st.paths.db_file()).unwrap();
    db.merge_scan(&scanned, &[Source::Steam, Source::Lutris]).unwrap();
    w.st.reload_library();
    settle(&mut w.st);
    let mut all = w.st.library.games.clone();
    for g in &mut all {
        if let Some((.., modes)) = games.iter().find(|(_, n, ..)| *n == g.name) {
            g.meta.features = modes.iter().map(|m| m.to_string()).collect();
        }
    }
    w.st.library.replace(all);
    w.st.config.save_backups.show_mark = true;
    w
}

fn id(w: &World, name: &str) -> GameId {
    w.st.library.games.iter().find(|g| g.name == name).unwrap().id
}

fn count(w: &mut World, name: &str) -> usize {
    w.st.count_saves();
    settle(&mut w.st);
    w.st.backups_of(id(w, name)).len()
}

fn mark(w: &World, name: &str) -> Option<i64> {
    mark_of(&w.st.saves, &w.st.config.save_backups, w.st.library.get(id(w, name)).unwrap())
}

const ONLINE: [&str; 3] = ["Brawlhalla", "Fall Guys", "Rocket League"];
/// The one the save-location list doesn't have: no folder is guessed for it.
const NOT_LISTED: &str = "Fall Guys";

#[test]
fn online_games_are_left_out_of_automatic_backups() {
    let mut w = online();
    w.st.back_up_all_saves();
    settle(&mut w.st);
    let last = w.st.saves.last_all.clone().unwrap();
    let mut made: Vec<_> = last.made.iter().map(|(_, n, _)| n.as_str()).collect();
    made.sort();
    assert_eq!(made, ["Made-up Realm", "Made-up Worlds"], "{last:?}");
    for name in ONLINE {
        let i = id(&w, name);
        assert!(last.left.iter().any(|(g, _, o)| *g == i && *o == Outcome::Online), "{name}: {last:?}");
        w.st.back_up_as(&[i], Kind::AfterPlay, false);
        settle(&mut w.st);
        w.st.back_up_as(&[i], Kind::Timed, false);
        settle(&mut w.st);
        assert_eq!((count(&mut w, name), mark(&w, name)), (0, None), "{name}");
        w.st.look_for_page(i);
        settle(&mut w.st);
        let said = w.st.save_status(i).unwrap();
        assert_eq!(said, SaveStatus::Online, "{name}");
        assert!(said.line(0).contains("kept on its servers"), "{}", said.line(0));
    }
    // Several players only, by its details: nothing is guessed, and nothing else follows.
    let arena = id(&w, "Made-up Arena");
    assert!(last.left.iter().any(|(g, _, o)| *g == arena && matches!(o, Outcome::NoSaves { known: false, .. })));
    assert_eq!(LeftOut::of(&Outcome::Online).heading(), "Online games");
}

/// "Back up now" still backs one up; that backup stays, isn't marked, and can be restored.
#[test]
fn an_online_game_is_backed_up_by_hand_and_restored() {
    for name in ONLINE {
        let mut w = online();
        let i = id(&w, name);
        w.st.back_up_game_saves(i);
        settle(&mut w.st);
        if name == NOT_LISTED {
            assert_eq!(count(&mut w, name), 0, "only a folder the player adds");
            continue;
        }
        assert_eq!((count(&mut w, name), mark(&w, name)), (1, None), "{name}");
        w.st.back_up_all_saves();
        settle(&mut w.st);
        assert_eq!(count(&mut w, name), 1, "nothing is removed");
        let b = w.st.latest_backup(i).unwrap();
        let file = b.roots[0].0.clone();
        fs::remove_dir_all(&file).unwrap();
        assert!(w.restore(i, b.path).is_ok(), "{name}");
        assert!(file.is_dir(), "{name}");
    }
}

/// A folder the player added, or when they chose to have it backed up, counts.
#[test]
fn an_online_game_is_backed_up_as_the_player_set_it() {
    for name in ONLINE {
        for own in [true, false] {
            if name == NOT_LISTED && !own {
                continue;
            }
            let mut w = online();
            let i = id(&w, name);
            if own {
                let mine = w.home.join("mine");
                put(&mine.join("replay.bin"), b"a replay");
                w.st.add_own_save_folder(i, mine);
            } else {
                w.st.set_game_when(i, Some(When::ByHand));
                w.st.back_up_all_saves();
                settle(&mut w.st);
                assert_eq!(count(&mut w, name), 0, "{name}: only by hand");
                w.st.set_game_when(i, Some(When::Daily));
            }
            settle(&mut w.st);
            w.st.back_up_as(&[i], Kind::Timed, false);
            settle(&mut w.st);
            assert_eq!(count(&mut w, name), 1, "{name}, own folder: {own}");
            assert!(mark(&w, name).is_some(), "{name}");
            w.st.look_for_page(i);
            settle(&mut w.st);
            assert!(w.st.save_status(i).unwrap().backed_up(), "{name}: {:?}", w.st.save_status(i));
        }
    }
}
