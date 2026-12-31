//! Saves in a store app's own folder: Ubisoft Connect keeps its games' saves in `savegames`, next
//! to the app itself, its settings and its sign-in. Made-up games in a test home.

use super::restore_tests::{prefix, put, world};
use super::*;
use crate::client_launch::{Args, Kind as Client};
use crate::model::ScannedGame;
use crate::scan::winprefix::Runner;
use std::collections::BTreeMap;
use std::fs;

/// Every file and folder below `dir`: what a file holds, and when it was written.
fn all(dir: &Path) -> BTreeMap<PathBuf, Option<(Vec<u8>, std::time::SystemTime)>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let (p, m) = (e.path(), e.metadata().unwrap());
            if m.is_dir() {
                todo.push(p.clone());
            }
            let held = m.is_file().then(|| (fs::read(&p).unwrap(), m.modified().unwrap()));
            out.insert(p, held);
        }
    }
    out
}

#[test]
fn restoring_a_ubisoft_games_saves_leaves_the_rest_of_the_store_app_alone() {
    let mut w = world(&["<root>/savegames/<storeUserId>/46"]);
    let p = w.home.join("Games/ubisoft");
    prefix(&p, "steamuser");
    put(&p.join("system.reg"), b"WINE REGISTRY Version 2\n");
    let app = p.join("drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher");
    let user = app.join("savegames/0f1e2d3c-aaaa-bbbb-cccc-0123456789ab");
    let save = user.join("46/1.save");
    put(&save, b"the save");
    put(&user.join("99/1.save"), b"another game's");
    put(&app.join("upc.exe"), b"the app");
    put(&app.join("cache/settings/settings"), b"the app's settings");
    put(&app.join("games/Valley/valley.exe"), b"the game");
    let local = p.join("drive_c/users/steamuser/AppData/Local/Ubisoft Game Launcher");
    put(&local.join("a-sign-in.dat"), b"not Lodestar's to touch");

    let mut a = Args::new(Client::Generic, &p, &app.join("UbisoftConnect.exe"), &Runner::Unknown);
    a.client = "ubisoft".into();
    a.args = vec!["uplay://launch/46/0".into()];
    let mut g = ScannedGame::new(Source::Ubisoft, "46", "Made-up Valley");
    g.install_dir = Some(app.join("games/Valley"));
    g.launch = Some(a.spec());
    let mut db = crate::db::Db::open(&w.st.paths.db_file()).unwrap();
    db.merge_scan(&[g], &[Source::Ubisoft]).unwrap();
    w.st.reload_library();
    let id = w.st.library.games[0].id;

    w.back_up(id, Kind::AfterPlay);
    let b = w.st.latest_backup(id).unwrap();
    assert_eq!(b.files, 1, "only the game's own save: nothing of the app is in the backup");

    // Played on, and the save lost.
    for lost in [false, true] {
        put(&save, b"played on");
        if lost {
            fs::remove_dir_all(user.join("46")).unwrap();
        }
        let others = |m: BTreeMap<_, _>| {
            m.into_iter().filter(|(f, _): &(PathBuf, _)| !f.starts_with(user.join("46"))).collect::<BTreeMap<_, _>>()
        };
        let before = others(all(&p));
        w.restore(id, b.path.clone()).unwrap();
        assert_eq!(fs::read(&save).unwrap(), b"the save");
        assert!(others(all(&p)) == before, "something else in the store app's folder changed");
    }
}
