//! Backups of a game that isn't in the library, restored to one the player picks. Made-up games in a
//! test home.

use super::restore_tests::{World, put, world};
use super::tests::settle;
use super::*;
use std::fs;

fn instance(w: &World, name: &str) -> PathBuf {
    let dir = w.home.join("PrismLauncher/instances").join(name);
    put(&dir.join("instance.cfg"), b"[General]");
    put(&dir.join("minecraft/options.txt"), b"fov:70");
    dir
}

fn level(instance: &Path, world: &str) -> PathBuf {
    instance.join("minecraft/saves").join(world).join("level.dat")
}

/// The backup folder of `from` is brought to `to`, and nothing else.
fn bring(from: &World, to: &mut World) {
    let dir = |w: &World| w.st.config.save_backups.folder.clone().unwrap();
    let (src, dst) = (dir(from), dir(to));
    let mut todo = vec![src.clone()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                put(&dst.join(p.strip_prefix(&src).unwrap()), &fs::read(&p).unwrap());
            }
        }
    }
    to.st.count_saves();
    settle(&mut to.st);
}

/// "Old Pack" was backed up on another computer; here are the instances `names`, each with a world
/// "Here", and none of its name.
fn new_computer(names: &[&str]) -> (World, Vec<GameId>, Vec<PathBuf>, PathBuf) {
    let mut old = world(&[]);
    let dir = instance(&old, "Old Pack");
    put(&level(&dir, "Castle"), b"the castle");
    let id = old.instances(&[("Minecraft: Old Pack", &dir)])[0];
    old.back_up(id, Kind::Manual);

    let mut w = world(&[]);
    let dirs: Vec<PathBuf> = names.iter().map(|n| instance(&w, n)).collect();
    dirs.iter().for_each(|d| put(&level(d, "Here"), b"played here"));
    let titles: Vec<String> = names.iter().map(|n| format!("Minecraft: {n}")).collect();
    let of: Vec<(&str, &Path)> = titles.iter().map(String::as_str).zip(dirs.iter().map(PathBuf::as_path)).collect();
    let ids = w.instances(&of);
    bring(&old, &mut w);
    let backup = stray(&w).expect("the old computer's").1;
    (w, ids, dirs, backup)
}

/// The backups of no game in the library: their key, and the newest one.
fn stray(w: &World) -> Option<(String, PathBuf)> {
    let e = w.st.backed_up_games().into_iter().find(|e| e.id.is_none())?;
    Some((e.key.clone(), e.latest()?.path.clone()))
}

fn give(w: &mut World, id: GameId, backup: &Path) -> Result<String, String> {
    w.st.restore_to(id, backup.to_path_buf());
    settle(&mut w.st);
    w.st.saves.restored.clone().expect("how it went").1
}

/// An instance with another name on a new computer: nothing is its until the player picks it, the
/// question names both, and its worlds come back beside those that are there.
#[test]
fn an_instances_backup_is_restored_to_one_with_another_name() {
    let (mut w, ids, dirs, backup) = new_computer(&["New Pack"]);
    let (id, dir) = (ids[0], &dirs[0]);
    let key = stray(&w).unwrap().0;
    assert!(w.st.backups_of(id).is_empty() && w.st.given_to(id).is_empty());
    assert_eq!(w.st.give_targets(&key), [id]);
    let asked = w.st.given_note(id, &backup).unwrap();
    assert!(asked.contains("Minecraft: Old Pack") && asked.contains("Minecraft: New Pack"), "{asked}");
    assert!(!level(dir, "Castle").exists() && w.st.config.save_backups.given.is_empty(), "only asked");

    give(&mut w, id, &backup).unwrap();
    assert_eq!(fs::read(level(dir, "Castle")).unwrap(), b"the castle");
    assert_eq!(fs::read(level(dir, "Here")).unwrap(), b"played here");
    assert_eq!(w.st.given_to(id), [(key.clone(), "Minecraft: Old Pack".to_string())]);
    assert_eq!(w.st.config.save_backups.given[&key].name, "Minecraft: New Pack");
    assert!(w.st.backups_of(id).iter().any(|b| b.path == backup), "listed with its own");
    assert!(stray(&w).is_none(), "one entry for both");
    assert!(w.st.given_note(id, &backup).is_none(), "not asked about again");
}

/// The same instance under another home folder needs no picking: its name says whose they are.
#[test]
fn an_instance_of_the_same_name_in_another_home_is_found() {
    let mut old = world(&[]);
    let dir = instance(&old, "Same Pack");
    put(&level(&dir, "Castle"), b"the castle");
    let id = old.instances(&[("Minecraft: Same Pack", &dir)])[0];
    old.back_up(id, Kind::Manual);
    let mut w = world(&[]);
    let dir = w.home.join("Games/Launcher/instances/Same Pack (1)");
    put(&dir.join("instance.cfg"), b"[General]");
    put(&dir.join(".minecraft/options.txt"), b"fov:70");
    let id = w.instances(&[("Minecraft: Same Pack", &dir)])[0];
    bring(&old, &mut w);
    // (Its folder there isn't here.)
    drop(old);
    assert!(stray(&w).is_none());
    let backup = w.st.latest_backup(id).unwrap().path;
    w.restore(id, backup).unwrap();
    assert_eq!(fs::read(dir.join(".minecraft/saves/Castle/level.dat")).unwrap(), b"the castle");
}

/// A wrong pick: taken back, the backups are apart again and can go to the right game. What the wrong
/// one had is in its "Before a restore" backup, and no save is changed by taking it back.
#[test]
fn a_wrong_pick_is_taken_back() {
    let (mut w, ids, dirs, backup) = new_computer(&["Wrong Pack", "Right Pack"]);
    // (The same world name: the restore replaces it.)
    put(&level(&dirs[0], "Castle"), b"another castle");
    give(&mut w, ids[0], &backup).unwrap();
    assert_eq!(fs::read(level(&dirs[0], "Castle")).unwrap(), b"the castle");
    let key = w.st.given_to(ids[0])[0].0.clone();
    w.st.take_back(&key);
    settle(&mut w.st);
    assert_eq!(fs::read(level(&dirs[0], "Castle")).unwrap(), b"the castle", "saves stay as they are");
    assert!(w.st.config.save_backups.given.is_empty() && w.st.given_to(ids[0]).is_empty());
    assert_eq!(stray(&w), Some((key.clone(), backup.clone())), "apart again");
    let its = w.st.backups_of(ids[0]);
    let before = its.iter().find(|b| b.kind == Kind::BeforeRestore).expect("the copy made first").path.clone();
    assert!(its.iter().all(|b| b.path != backup));

    give(&mut w, ids[1], &backup).unwrap();
    assert_eq!(fs::read(level(&dirs[1], "Castle")).unwrap(), b"the castle");
    w.restore(ids[0], before).unwrap();
    assert_eq!(fs::read(level(&dirs[0], "Castle")).unwrap(), b"another castle");
}

/// What the player picked is kept in the settings, and holds only while the backups' own game isn't in
/// the library and the picked one is.
#[test]
fn a_pick_gives_way_to_the_backups_own_game() {
    let (mut w, ids, dirs, backup) = new_computer(&["New Pack"]);
    give(&mut w, ids[0], &backup).unwrap();
    let text = toml::to_string(&w.st.config.save_backups).unwrap();
    let read: crate::saves::SavesConfig = toml::from_str(&text).unwrap();
    assert_eq!(read.given, w.st.config.save_backups.given);
    assert_eq!(read.given.len(), 1);

    let old = instance(&w, "Old Pack");
    let both = w.instances(&[("Minecraft: New Pack", &dirs[0]), ("Minecraft: Old Pack", &old)]);
    assert!(w.st.given_to(both[0]).is_empty());
    assert!(w.st.backups_of(both[0]).iter().all(|b| b.path != backup));
    assert!(w.st.backups_of(both[1]).iter().any(|b| b.path == backup), "its own again");
    assert!(w.st.give_targets(&w.st.config.save_backups.given.keys().next().unwrap().clone()).is_empty());
}

/// While a restore can't start, picking a game changes nothing.
#[test]
fn a_pick_is_not_kept_while_a_game_runs() {
    let (mut w, ids, dirs, backup) = new_computer(&["New Pack"]);
    w.st.launcher.pretend_running(ids[0]);
    w.st.restore_to(ids[0], backup.clone());
    settle(&mut w.st);
    assert!(w.st.config.save_backups.given.is_empty() && stray(&w).is_some());
    assert!(!level(&dirs[0], "Castle").exists());
}
