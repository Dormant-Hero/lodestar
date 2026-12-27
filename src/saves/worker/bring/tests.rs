use super::*;
use crate::saves::manifest::{Data, Entry, FileEntry};
use std::fs;

const SAVES: &str = "AppData/Roaming/Made-up Valley";

/// A test home where the itch app has run a game in Wine's own prefix.
struct Home {
    tmp: tempfile::TempDir,
    m: Manifest,
}

impl Home {
    fn new() -> Home {
        let file = |path: &str| FileEntry { path: path.into(), tags: vec!["save".into()], ..Default::default() };
        let entry = Entry {
            name: "Made-up Valley".into(),
            files: vec![file("<winAppData>/Made-up Valley"), file("<base>/slots")],
            ..Default::default()
        };
        let h = Home {
            tmp: tempfile::tempdir().unwrap(),
            m: Manifest::new(Data { games: vec![entry], ..Default::default() }),
        };
        fs::create_dir_all(h.at("games/valley")).unwrap();
        fs::create_dir_all(h.at(".wine/drive_c/users/mia/AppData/Roaming")).unwrap();
        h
    }
    fn at(&self, p: &str) -> PathBuf {
        self.tmp.path().join("home").join(p)
    }
    fn write(&self, p: &str, text: &str) -> PathBuf {
        let p = self.at(p);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        p
    }
    fn itch_save(&self, name: &str, text: &str) -> PathBuf {
        self.write(&format!(".wine/drive_c/users/mia/{SAVES}/{name}"), text)
    }
    fn own_save(&self, name: &str) -> PathBuf {
        self.at(&format!("Games/Lodestar/Valley/drive_c/users/steamuser/{SAVES}/{name}"))
    }
    fn ctx(&self) -> Ctx {
        let root = self.tmp.path();
        Ctx {
            folder: root.join("backups"),
            chosen: false,
            limits: Default::default(),
            paths: crate::config::Paths {
                home: root.join("home"),
                config_dir: root.join("config"),
                data_dir: root.join("data"),
                cache_dir: root.join("cache"),
            },
            scan: Default::default(),
            online: false,
            cloud_backed: vec![],
        }
    }
    fn ways(&self) -> Ways {
        let app = GameInfo {
            id: 1,
            game: archive::GameRef { source: "itch".into(), source_id: "cave".into(), name: "Made-up Valley".into() },
            names: vec!["Made-up Valley".into()],
            install_dir: Some(self.at("games/valley")),
            windows: Some(true),
            itch: true,
            ..Default::default()
        };
        let prefix = Some(self.at("Games/Lodestar/Valley"));
        let own = GameInfo { itch: false, launch_prefix: prefix, ..app.clone() };
        Ways { games: Box::new([app, own]) }
    }
    fn look(&self) -> ItchSaves {
        look(&self.ways(), &self.ctx().env(), Some(&self.m))
    }
    /// The copy, with a stand-in for Proton that makes a bare prefix.
    fn copy(&self) -> Result<usize, String> {
        let make = |_: &LaunchSpec| {
            fs::create_dir_all(self.at("Games/Lodestar/Valley/drive_c/users/steamuser/AppData/Roaming")).unwrap();
            Ok(())
        };
        self.copy_with(&make)
    }
    fn copy_with(&self, make: &dyn Fn(&LaunchSpec) -> Result<(), String>) -> Result<usize, String> {
        copy(&self.ctx(), &self.ways(), &LaunchSpec::Url(String::new()), make, Some(&self.m), &Default::default())
    }
}

#[test]
fn saves_are_copied_to_the_new_prefix_and_stay_in_itchs() {
    let h = Home::new();
    assert_eq!(h.look(), ItchSaves::default());
    assert!(h.copy().is_err(), "nothing to copy");
    assert!(!h.at("Games/Lodestar/Valley").exists(), "and no prefix made for it");

    let (one, two) = (h.itch_save("1.sav", "level 3"), h.itch_save("sub/2.sav", "level 4"));
    let other = h.write(".wine/drive_c/users/mia/AppData/Roaming/Another Game/1.sav", "not ours");
    let registry = h.write(".wine/user.reg", "[Software]");
    assert_eq!(h.look(), ItchSaves { files: 2, bytes: 14, ..Default::default() });
    assert_eq!(h.copy(), Ok(2));
    assert_eq!(fs::read_to_string(h.own_save("1.sav")).unwrap(), "level 3");
    assert_eq!(fs::read_to_string(h.own_save("sub/2.sav")).unwrap(), "level 4");
    for kept in [one, two, other, registry] {
        assert!(kept.is_file(), "{}", kept.display());
    }
    let own = h.at("Games/Lodestar/Valley");
    assert!(!own.join("drive_c/users/steamuser/AppData/Roaming/Another Game").exists());
    assert!(!own.join("user.reg").exists());
    assert!(!h.tmp.path().join("backups").exists(), "the player's backups aren't touched");
    assert!(h.look().already);
}

#[test]
fn saves_in_the_new_prefix_are_never_written_over() {
    let h = Home::new();
    h.itch_save("1.sav", "old");
    let mine = h.write(&format!("Games/Lodestar/Valley/drive_c/users/steamuser/{SAVES}/1.sav"), "newer");
    assert!(h.look().already);
    assert!(h.copy().unwrap_err().contains("already"));
    assert_eq!(fs::read_to_string(mine).unwrap(), "newer");
}

#[test]
fn a_prefix_that_cant_be_made_copies_nothing() {
    let h = Home::new();
    let save = h.itch_save("1.sav", "level 3");
    assert_eq!(h.copy_with(&|_| Err("no".into())), Err("no".into()));
    assert!(h.copy_with(&|_| Ok(())).is_err(), "said to be made, but it isn't there");
    assert!(save.is_file() && !h.own_save("1.sav").exists());
    // Tried again, with the backup from before.
    assert_eq!(h.copy(), Ok(1));
}

/// Plain Wine makes a prefix's Documents a link to the home folder's.
#[test]
fn saves_in_the_home_folders_documents_are_copied_too() {
    let mut h = Home::new();
    let path = "<winDocuments>/My Games/Made-up Valley";
    let file = FileEntry { path: path.into(), tags: vec!["save".into()], ..Default::default() };
    let entry = Entry { name: "Made-up Valley".into(), files: vec![file], ..Default::default() };
    h.m = Manifest::new(Data { games: vec![entry], ..Default::default() });
    let save = h.write("Documents/My Games/Made-up Valley/1.sav", "level 3");
    std::os::unix::fs::symlink(h.at("Documents"), h.at(".wine/drive_c/users/mia/Documents")).unwrap();
    assert_eq!(h.look(), ItchSaves { files: 1, bytes: 7, ..Default::default() });
    let user = h.at("Games/Lodestar/Valley/drive_c/users/steamuser");
    let make = |_: &LaunchSpec| {
        fs::create_dir_all(user.join("Documents")).unwrap();
        Ok(())
    };
    assert_eq!(h.copy_with(&make), Ok(1));
    assert_eq!(fs::read_to_string(user.join("Documents/My Games/Made-up Valley/1.sav")).unwrap(), "level 3");
    assert!(save.is_file());
}

/// A folder the player added themselves: nobody knows whether the game finds it from the new prefix.
#[test]
fn saves_in_another_place_are_said_to_be_there() {
    let h = Home::new();
    let save = h.write("elsewhere/valley/1.sav", "level 3");
    let mut ways = h.ways();
    ways.games.iter_mut().for_each(|g| g.own = vec![save.parent().unwrap().into()]);
    let l = look(&ways, &h.ctx().env(), Some(&h.m));
    assert_eq!((l.files, l.beside, l.elsewhere, l.already), (0, false, true, false));
}

#[test]
fn saves_in_the_games_own_folder_need_no_copy() {
    let h = Home::new();
    h.write("games/valley/slots/1.sav", "level 3");
    let l = h.look();
    assert_eq!((l.files, l.beside, l.already), (0, true, false));
}
