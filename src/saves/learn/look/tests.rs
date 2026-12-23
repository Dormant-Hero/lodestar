use super::*;
use crate::saves::archive::GameRef;
use crate::saves::manifest::{Data, Entry, FileEntry};
use std::fs;

struct Home {
    _dir: tempfile::TempDir,
    env: Env,
    prefix: PathBuf,
    kept: PathBuf,
}

const NEVER: &dyn Fn() -> bool = &|| false;

impl Home {
    /// A prefix several games share.
    fn new() -> Home {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let prefix = home.join("prefix");
        fs::create_dir_all(prefix.join("drive_c/users/me/AppData/Roaming")).unwrap();
        let env =
            Env { xdg_data: home.join(".local/share"), xdg_config: home.join(".config"), home, ..Default::default() };
        let kept = dir.path().join("kept");
        Home { _dir: dir, env, prefix, kept }
    }

    fn game(&self, name: &str) -> GameInfo {
        GameInfo {
            game: GameRef { source: "manual".into(), source_id: name.into(), name: name.into() },
            names: vec![name.into()],
            launch_prefix: Some(self.prefix.clone()),
            install_dir: Some(self.prefix.join("drive_c/Games").join(name)),
            ..Default::default()
        }
    }

    fn write(&self, rel: &str) -> PathBuf {
        let p = self.prefix.join("drive_c").join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b"x").unwrap();
        p
    }

    /// `name` was played since `started`, beside `others`.
    fn look(&self, name: &str, others: &[GameInfo], started: i64, m: &Manifest) -> Option<usize> {
        let play = Play { game: self.game(name), others: others.to_vec(), started };
        after_play(&play, &self.env, m, &self.kept, NEVER)
    }

    fn folders(&self, name: &str) -> Vec<Folder> {
        load(&self.kept).unwrap().games.get(&self.game(name).game.key()).cloned().unwrap_or_default().folders
    }

    /// The folders kept for `name`, from the user's folder.
    fn found(&self, name: &str) -> Vec<(String, Sure)> {
        let user = self.prefix.join("drive_c/users/me");
        let rel = |p: &Path| p.strip_prefix(&user).unwrap_or(p).display().to_string();
        self.folders(name).iter().map(|f| (rel(&f.path), f.sure)).collect()
    }
}

fn none() -> Manifest {
    Manifest::new(Data::default())
}

/// The list knows `name`, whose saves are in `path`.
fn list(name: &str, path: &str) -> Manifest {
    let files = vec![FileEntry { path: path.into(), ..Default::default() }];
    Manifest::new(Data { games: vec![Entry { name: name.into(), files, ..Default::default() }], ..Default::default() })
}

/// A second later than every date so far, and that second.
fn later() -> i64 {
    std::thread::sleep(Duration::from_millis(1100));
    let now = crate::model::now_unix();
    // Files' dates come from a clock a little behind.
    std::thread::sleep(Duration::from_millis(30));
    now
}

const ROAMING: &str = "users/me/AppData/Roaming";

#[test]
fn only_what_changed_in_the_play_counts() {
    let h = Home::new();
    h.write(&format!("{ROAMING}/Emu/111/save.dat"));
    let start = later();
    let new = h.write(&format!("{ROAMING}/Emu/222/save.dat"));
    // Its content dated years ago, as some programs do.
    let old = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000);
    fs::File::options().write(true).open(&new).unwrap().set_modified(old).unwrap();
    assert_eq!(h.look("Quest", &[], start, &none()), Some(1));
    assert_eq!(h.found("Quest"), [("AppData/Roaming/Emu/222".to_string(), Sure::Clear)]);
    let f = &h.folders("Quest")[0];
    assert_eq!((f.files, f.bytes, f.plays.len(), f.between), (1, 1, 1, 0));
    assert!(f.newest >= start);
    // No file's name is kept.
    assert!(!fs::read_to_string(file(&h.kept)).unwrap().contains("save.dat"));
}

#[test]
fn a_game_whose_saves_are_known_is_not_looked_at() {
    let h = Home::new();
    h.write(&format!("{ROAMING}/Quest/a.sav"));
    h.write(&format!("{ROAMING}/Emu/1234/save.dat"));
    let known = list("Quest", "<winAppData>/Quest");
    assert_eq!(h.look("Quest", &[], 0, &known), None);
    // The player added a folder.
    let game = GameInfo { own: vec![h.prefix.join("x")], ..h.game("Quest") };
    assert_eq!(after_play(&Play { game, others: vec![], started: 0 }, &h.env, &none(), &h.kept, NEVER), None);
    assert!(!file(&h.kept).exists());
    // Known, with nothing at its paths: looked at.
    assert_eq!(h.look("Quest", &[], 0, &list("Quest", "<winAppData>/Elsewhere")), Some(2));
}

/// Two games in one folder outside the prefix, and a folder in it the player gave the other one.
#[test]
fn a_folder_given_to_another_game_is_its_own_outside_the_prefix_too() {
    let h = Home::new();
    let games = h.env.home.join("Games");
    let save = games.join("saves/slot1.sav");
    let mine = GameInfo { install_dir: Some(games.clone()), ..h.game("Quest") };
    let theirs = |own: Vec<PathBuf>| GameInfo { install_dir: Some(games.clone()), own, ..h.game("Other") };
    let twice = |other: GameInfo| {
        let _ = fs::remove_dir_all(&h.kept);
        for _ in 0..2 {
            let started = later();
            fs::create_dir_all(save.parent().unwrap()).unwrap();
            fs::write(&save, b"x").unwrap();
            let play = Play { game: mine.clone(), others: vec![other.clone()], started };
            after_play(&play, &h.env, &none(), &h.kept, NEVER);
        }
        h.found("Quest").len()
    };
    assert_eq!(twice(theirs(vec![])), 1);
    assert_eq!(twice(theirs(vec![games.join("saves")])), 0);
}

#[test]
fn what_the_list_gives_another_game_is_its_own() {
    let h = Home::new();
    h.write(&format!("{ROAMING}/Other/a.sav"));
    h.write(&format!("{ROAMING}/Emu/1234/save.dat"));
    let other = h.game("Other");
    let m = list("Other", "<winAppData>/Other");
    assert_eq!(h.look("Quest", std::slice::from_ref(&other), 0, &m), Some(1));
    assert_eq!(h.found("Quest"), [("AppData/Roaming/Emu/1234".to_string(), Sure::Clear)]);
    // Another game's id: only shown. The same game's from another store isn't another's.
    let by_id = |name: &str| GameInfo { steam_appid: Some(1234), ..h.game(name) };
    h.look("Quest", &[other.clone(), by_id("Third")], 0, &m);
    assert_eq!(h.found("Quest")[0].1, Sure::Unsure);
    h.look("Quest", &[other, by_id("QUEST")], 0, &m);
    assert_eq!(h.found("Quest")[0].1, Sure::Clear);
}

#[test]
fn links_logins_and_what_is_left_out_are_not_followed() {
    let h = Home::new();
    let user = h.prefix.join("drive_c/users/me");
    // The player's own Documents, linked into the prefix.
    let docs = h.env.home.join("Documents");
    fs::create_dir_all(docs.join("Thing")).unwrap();
    fs::write(docs.join("Thing/save1.dat"), b"x").unwrap();
    std::os::unix::fs::symlink(&docs, user.join("Documents")).unwrap();
    std::os::unix::fs::symlink(docs.join("Thing"), user.join("AppData/Roaming/Linked")).unwrap();
    h.write("windows/temp/save1.dat");
    // A login file from before the play.
    h.write(&format!("{ROAMING}/Web/profile/Cookies"));
    let start = later();
    h.write(&format!("{ROAMING}/Web/save1.dat"));
    fs::write(docs.join("Thing/save1.dat"), b"y").unwrap();
    let off = h.write(&format!("{ROAMING}/Off/save1.dat"));
    let game = GameInfo { off: vec![off.parent().unwrap().into()], ..h.game("Quest") };
    let play = Play { game, others: vec![], started: start };
    assert_eq!(after_play(&play, &h.env, &none(), &h.kept, NEVER), Some(0));
    assert_eq!(h.found("Quest"), []);
}

#[test]
fn a_second_play_and_a_change_between_plays() {
    let h = Home::new();
    let save = "Games/Quest/data/slots/save1.dat";
    h.write(save);
    let dir = h.prefix.join("drive_c/Games/Quest/data/slots").display().to_string();
    assert_eq!(h.look("Quest", &[], 0, &none()), Some(1));
    assert_eq!(h.found("Quest"), [(dir.clone(), Sure::Waiting)]);
    let key = h.game("Quest").game.key();
    let start = later();
    before_play(&key, start, &h.kept);
    h.write(save);
    h.look("Quest", &[], start, &none());
    assert_eq!(h.found("Quest"), [(dir.clone(), Sure::Clear)]);
    assert_eq!(h.folders("Quest")[0].plays.len(), 2);
    // Something changes it while the game doesn't run.
    later();
    h.write(save);
    let start = later();
    before_play(&key, start, &h.kept);
    assert_eq!(h.folders("Quest")[0].between, DOUBTED);
    h.write(save);
    h.look("Quest", &[], start, &none());
    assert_eq!(h.found("Quest"), [(dir, Sure::Unsure)]);
}

#[test]
fn what_changes_in_two_prefixes_is_no_ones() {
    let mut h = Home::new();
    h.write(&format!("{ROAMING}/Runtime/save1.dat"));
    h.look("First", &[], 0, &none());
    assert_eq!(h.found("First").len(), 1);
    let first = std::mem::replace(&mut h.prefix, h.env.home.join("second"));
    h.write(&format!("{ROAMING}/Runtime/save1.dat"));
    assert_eq!(h.look("Second", &[], 0, &none()), Some(0));
    // The same game, moved to another prefix: still its own.
    assert_eq!(h.look("First", &[], 0, &none()), Some(1));
    assert_ne!(first, h.prefix);
}

#[test]
fn a_stopped_look_or_a_newer_file_changes_nothing() {
    let h = Home::new();
    h.write(&format!("{ROAMING}/Emu/1234/save.dat"));
    let play = Play { game: h.game("Quest"), others: vec![], started: 0 };
    assert_eq!(after_play(&play, &h.env, &none(), &h.kept, &|| true), None);
    assert!(!file(&h.kept).exists());
    fs::create_dir_all(&h.kept).unwrap();
    // (Its other fields may not be what they are here.)
    let newer = format!(r#"{{"version":{},"games":["else"]}}"#, VERSION + 1);
    fs::write(file(&h.kept), &newer).unwrap();
    assert_eq!(h.look("Quest", &[], 0, &none()), None);
    before_play("manual-Quest", 5, &h.kept);
    assert_eq!(fs::read_to_string(file(&h.kept)).unwrap(), newer);
    // One that can't be read starts over.
    fs::write(file(&h.kept), "{").unwrap();
    assert_eq!(h.look("Quest", &[], 0, &none()), Some(1));
}

#[test]
fn too_many_files_are_left_alone() {
    let h = Home::new();
    for i in 0..5 {
        h.write(&format!("{ROAMING}/Big/{i}.sav"));
    }
    let walk = |left: usize, until| {
        let mut w = Walk::new(0, i64::MAX, NEVER);
        let mut left = left;
        w.go(&h.prefix, &mut left, until)
    };
    // (And the 6 folders on the way.)
    assert!(walk(11, None) && !walk(10, None));
    assert!(!walk(11, Some(Instant::now() - Duration::from_secs(1))));
}

#[test]
fn what_is_kept_is_bounded() {
    let find = |i: usize| Find {
        folder: format!("/f/{i:02}").into(),
        sure: if i == 13 { Sure::Clear } else { Sure::Unsure },
        files: 1,
        bytes: 1,
        newest: i as i64,
        by_id: false,
    };
    let had = merged(vec![], vec![find(0)], 1);
    let had = merged(had, (0..15).map(find).collect(), 2);
    assert_eq!(had.len(), FOLDERS);
    assert_eq!((had[0].path.as_path(), had[1].path.as_path()), (Path::new("/f/13"), Path::new("/f/00")));
    let had = (3..60).fold(had, |h, p| merged(h, vec![find(0)], p));
    let f = had.iter().find(|f| f.path == Path::new("/f/00")).unwrap();
    assert_eq!((f.plays.len(), f.plays.last()), (PLAYS, Some(&59)));
    let mut l = Learned::default();
    for p in 0..PREFIXES as u64 + 5 {
        l.note_places(p, 1, 0..PLACES as u64 + 5);
        l.note_places(p, 1, 99_999..100_000);
    }
    assert_eq!((l.prefixes.len(), l.prefixes[0].prefix, l.prefixes[0].seen.len()), (PREFIXES, 5, PLACES));
    assert_eq!(l.prefixes[0].seen.last(), Some(&99_999), "a full one still learns");
}

#[test]
fn a_folder_found_before_is_judged_again() {
    let h = Home::new();
    let web = format!("{ROAMING}/Web");
    h.write(&format!("{web}/save1.dat"));
    let start = later();
    h.look("Quest", &[], 0, &none());
    assert_eq!(h.found("Quest"), [("AppData/Roaming/Web".to_string(), Sure::Clear)]);
    // A login turned up in it.
    let cookies = h.write(&format!("{web}/Cookies"));
    h.look("Quest", &[], start, &none());
    assert_eq!(h.found("Quest"), []);
    fs::remove_file(cookies).unwrap();
    h.look("Quest", &[], 0, &none());
    assert_eq!(h.found("Quest").len(), 1);
    // The list gives it to another game now.
    h.look("Quest", &[h.game("Other")], later(), &list("Other", "<winAppData>/Web"));
    assert_eq!(h.found("Quest"), []);
}

#[test]
fn clear_folders_are_two_over_all_plays() {
    let h = Home::new();
    let mut start = 0;
    for (n, dirs) in [["A", "B"], ["C", "D"], ["A", "C"]].into_iter().enumerate() {
        for d in dirs {
            h.write(&format!("{ROAMING}/{d}/save1.dat"));
        }
        h.look("Quest", &[], start, &none());
        let clear = h.found("Quest").iter().filter(|(_, s)| *s == Sure::Clear).count();
        assert_eq!(clear, if n == 0 { 2 } else { 0 }, "play {n}");
        start = later();
    }
}

#[test]
fn a_play_that_wasnt_looked_at_is_still_its_own() {
    let h = Home::new();
    let save = format!("{ROAMING}/Emu/222/save.dat");
    h.write(&save);
    h.look("Quest", &[], 0, &none());
    let key = h.game("Quest").game.key();
    let between = || h.folders("Quest")[0].between;
    // Played again, no look: started again at once.
    later();
    h.write(&save);
    play_ended(std::slice::from_ref(&key), later(), &h.kept);
    before_play(&key, later(), &h.kept);
    assert_eq!(between(), 0);
    // Logs and settings that change in between say nothing.
    h.write(&format!("{ROAMING}/Emu/222/x.log"));
    before_play(&key, later(), &h.kept);
    assert_eq!(between(), 0);
    // Something else does, until it hasn't for a few starts.
    h.write(&save);
    before_play(&key, later(), &h.kept);
    assert_eq!(between(), DOUBTED);
    play_ended(std::slice::from_ref(&key), later(), &h.kept);
    for left in (0..DOUBTED).rev() {
        before_play(&key, crate::model::now_unix(), &h.kept);
        assert_eq!(between(), left);
    }
}

/// Reported: the list has only the folder a game keeps its settings in, and the store emulator it
/// runs with keeps its saves under the game's number.
#[test]
fn settings_the_list_finds_arent_its_saves() {
    let h = Home::new();
    let settings = "users/me/Documents/Maker/Quest/OkGame/Config";
    h.write(&format!("{settings}/UserEngine.ini"));
    h.write(&format!("{settings}/UserInput.ini"));
    let storage = "users/me/AppData/Local/SomeEmu/41410/Storage";
    h.write(&format!("{storage}/save0.qsd"));
    h.write(&format!("{storage}/profile.bin"));
    let m = list("Quest", "<winDocuments>/Maker/Quest/OkGame/Config");
    assert_eq!(h.look("Quest", &[], 0, &m), Some(1));
    let found = h.found("Quest");
    assert!(found.len() == 1 && found[0].0.starts_with("AppData/Local/SomeEmu/41410"), "{found:?}");
    // Once it finds a save there, nothing is learned.
    h.write(&format!("{settings}/slot1.sav"));
    assert_eq!(h.look("Quest", &[], 0, &m), None);
}

#[test]
fn games_in_one_folder_are_not_one_game() {
    let h = Home::new();
    let at = |name: &str, dir: &str| GameInfo { install_dir: Some(dir.into()), ..h.game(name) };
    assert!(!same_game(&at("Quest", "/g/Games"), &at("Harbor", "/g/Games")));
    assert!(same_game(&at("Quest 26", "/g/Quest"), &at("Quest 26 Settings", "/g/Quest")));
    assert!(!same_game(&at("Quest 26", "/g/a"), &at("Quest 26 Settings", "/g/b")));
    assert!(same_game(&at("Quest™ 26", "/g/a"), &at("QUEST 26", "/g/b")));
}

#[test]
fn a_prefix_or_a_user_by_another_name_is_the_same() {
    let h = Home::new();
    h.write(&format!("{ROAMING}/Other/save1.dat"));
    let alias = h.env.home.join("alias");
    std::os::unix::fs::symlink(&h.prefix, &alias).unwrap();
    std::os::unix::fs::symlink("me", h.prefix.join("drive_c/users/marko")).unwrap();
    // The list's folder for a game whose prefix is named by a link to this one.
    let other = GameInfo { launch_prefix: Some(alias.clone()), ..h.game("Other") };
    assert_eq!(h.look("Quest", &[other], 0, &list("Other", "<winAppData>/Other")), Some(0));
    // The player's, by another name of the user.
    let own = vec![h.prefix.join("drive_c/users/marko/AppData/Roaming/Other")];
    let other = GameInfo { own, launch_prefix: None, ..h.game("Other") };
    assert_eq!(h.look("Quest", &[other], 0, &none()), Some(0));
    assert_eq!(h.look("Quest", &[], 0, &none()), Some(1));
    // `users` itself a link out of the prefix: not followed.
    let users = h.prefix.join("drive_c/users");
    fs::rename(&users, h.env.home.join("real-users")).unwrap();
    std::os::unix::fs::symlink(h.env.home.join("real-users"), &users).unwrap();
    assert_eq!(h.look("Quest", &[], 0, &none()), None);
}

#[test]
fn a_folder_inside_the_games_is_read_once() {
    let h = Home::new();
    let dir = h.env.home.join("Quest");
    let bin = dir.join("bin");
    fs::create_dir_all(bin.join("data")).unwrap();
    for i in 0..super::super::INSTALL_FILES / 2 {
        fs::write(bin.join(format!("data/save{i}.dat")), b"x").unwrap();
    }
    let game = GameInfo { install_dir: Some(dir), bases: vec![bin.clone()], ..h.game("Quest") };
    let play = Play { game, others: vec![], started: 0 };
    assert_eq!(after_play(&play, &h.env, &none(), &h.kept, NEVER), Some(1));
    assert_eq!(h.folders("Quest")[0].files, super::super::INSTALL_FILES / 2);
}
