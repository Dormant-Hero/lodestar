use super::*;
use crate::model::{GameId, Source};
use crate::scan::ScanContext;
use crate::sharing::games::Told;
use crate::sharing::identity::Identity;

fn game(id: GameId, name: &str, ready: bool) -> Shown {
    let source = "manual".into();
    let told = Told { id, name: name.into(), source, store_id: None, installed: true, version: None, rom: None };
    Shown { told, size: None, pc: None, ready }
}

fn names(db: &Db) -> Vec<String> {
    let all = db.load_all().unwrap().into_iter();
    all.filter(|g| g.source == Source::Paired).map(|g| g.name).collect()
}

/// The list is kept, so the other PC needn't be on. What it didn't look at yet, or doesn't give, isn't there.
#[test]
fn a_scan_lists_the_games_that_can_be_copied() {
    let home = tempfile::tempdir().unwrap();
    let mut db = Db::open_memory().unwrap();
    let key = Identity::read(&Identity::new_key().unwrap()).unwrap().public();
    db.add_paired_pc(&key, "Desktop", "", 1).unwrap();
    let pc = db.paired_pcs().unwrap().remove(0);
    let mut ctx = ScanContext::from_config(&Default::default());
    (ctx.home, ctx.data_dir, ctx.xdg_data_dirs) = (home.path().into(), home.path().join("data"), vec![]);
    ctx.config.disabled_sources = Source::ALL.iter().map(|s| s.key().to_string()).collect();
    let games = vec![game(1, "Paper Maze", true), game(2, "Long Road", false)];
    lists::keep(&ctx.data_dir, pc.id, &key, games.clone()).unwrap();
    db.show_games_of(pc.id, false).unwrap();
    let scan = |db: &mut Db| crate::app::scan_into_library(db, &ctx, |_| {}).unwrap();
    scan(&mut db);
    assert!(names(&db).is_empty(), "the player switched it off");
    db.show_games_of(pc.id, true).unwrap();
    let (report, stats) = scan(&mut db);
    assert_eq!(names(&db), ["Paper Maze"]);
    assert_eq!((report.total(), stats.added), (0, 0), "nothing new was found on this PC");
    // Another PC got its number? Then it isn't that one's list.
    let other = Identity::read(&Identity::new_key().unwrap()).unwrap().public();
    lists::keep(&ctx.data_dir, pc.id, &other, games).unwrap();
    scan(&mut db);
    assert!(names(&db).is_empty());
}
