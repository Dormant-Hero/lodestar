use super::*;
use crate::achievements::{Achievement, Progress, Service};

fn rec(service: Service, list: &[(Option<f32>, Option<i64>)]) -> Record {
    let items: Vec<Item> = list
        .iter()
        .enumerate()
        .map(|(i, (r, t))| Item { name: format!("A{i}"), icon: None, rarity: *r, unlocked: *t })
        .collect();
    Record::build(service, &items, 1_000)
}

#[test]
fn rarer_grades_double_the_points_and_unknown_counts_as_uncommon() {
    let cases = [
        (100.0, Grade::Common, 10),
        (40.0, Grade::Common, 10),
        (39.9, Grade::Uncommon, 20),
        (15.0, Grade::Uncommon, 20),
        (14.99, Grade::Rare, 40),
        (5.0, Grade::Rare, 40),
        (4.9, Grade::VeryRare, 80),
        (1.0, Grade::VeryRare, 80),
        (0.99, Grade::Legendary, 160),
        (0.0, Grade::Legendary, 160),
    ];
    for (p, g, pts) in cases {
        assert_eq!(Grade::of(Some(p)), Some(g), "{p} %");
        assert_eq!(points(Some(p)), pts, "{p} %");
    }
    assert_eq!(Grade::of(None), None);
    assert_eq!(Grade::of(Some(f32::NAN)), None, "a broken share is unknown, not legendary");
    assert_eq!(points(None), UNKNOWN_POINTS);
    assert_eq!(UNKNOWN_POINTS, Grade::Uncommon.points());
}

#[test]
fn levels_come_fast_then_slower_and_never_end() {
    assert_eq!(points_for(1), 0);
    assert_eq!(points_for(2), 100);
    assert_eq!(points_for(3), 220);
    assert_eq!(points_for(10), 1_620);
    assert_eq!(points_for(25), 7_920);
    assert_eq!(points_for(50), 28_420);
    assert_eq!(points_for(96), 98_800);
    // From level 96 every level is 2 000 points, for ever.
    assert_eq!(level_step(95), 1_980);
    assert_eq!(level_step(96), 2_000);
    assert_eq!(level_step(5_000), 2_000);
    assert_eq!(points_for(97), 100_800);
    assert_eq!(points_for(200), 98_800 + 104 * 2_000);
    // Each level's total is the previous total plus its step.
    for l in 1..400 {
        assert_eq!(points_for(l + 1), points_for(l) + level_step(l), "level {l}");
    }
    assert_eq!(Level::of(0), Level { level: 1, into: 0, span: 100 });
    assert_eq!(Level::of(99), Level { level: 1, into: 99, span: 100 });
    assert_eq!(Level::of(100), Level { level: 2, into: 0, span: 120 });
    assert_eq!(Level::of(1_700), Level { level: 10, into: 80, span: 280 });
    assert_eq!(Level::of(98_799).level, 95);
    assert_eq!(Level::of(98_800), Level { level: 96, into: 0, span: 2_000 });
    assert_eq!(Level::of(1_000_000).level, 96 + (1_000_000 - 98_800) / 2_000);
    assert_eq!(Level::of(u64::MAX / 2).span, 2_000, "huge totals don't overflow");
    for p in [0u64, 1, 99, 100, 5_000, 98_799, 98_800, 98_801, 123_456] {
        let l = Level::of(p);
        assert!(l.into < l.span, "{p}: {l:?}");
        assert_eq!(points_for(l.level) + l.into, p);
    }
    let l = Level::of(160);
    assert_eq!(l.to_next(), 60);
    assert!((l.fraction() - 0.5).abs() < 1e-6);
}

#[test]
fn a_games_tier_follows_its_share_of_points_and_grandmaster_needs_everything() {
    assert_eq!(Tier::of(0, 100, 0, 10), None, "nothing earned: no tier");
    assert_eq!(Tier::of(10, 100, 1, 10), Some(Tier::Rookie));
    assert_eq!(Tier::of(15, 100, 2, 10), Some(Tier::Apprentice));
    assert_eq!(Tier::of(35, 100, 3, 10), Some(Tier::Journeyman));
    assert_eq!(Tier::of(60, 100, 5, 10), Some(Tier::Expert));
    assert_eq!(Tier::of(85, 100, 8, 10), Some(Tier::Master));
    assert_eq!(Tier::of(99, 100, 9, 10), Some(Tier::Master), "all but one is still Master");
    assert_eq!(Tier::of(100, 100, 10, 10), Some(Tier::Grandmaster));
    // Rare ones move you up faster than many common ones.
    let common_ones =
        rec(Service::Steam, &[(Some(80.0), Some(1)), (Some(80.0), Some(2)), (Some(80.0), Some(3)), (Some(0.5), None)]);
    let one_rare =
        rec(Service::Steam, &[(Some(80.0), None), (Some(80.0), None), (Some(80.0), None), (Some(0.5), Some(4))]);
    let tier = |r: &Record| {
        let (got, all) = r.points();
        Tier::of(got, all, r.earned(), r.total())
    };
    assert_eq!(common_ones.points(), (30, 190));
    assert_eq!(tier(&common_ones), Some(Tier::Apprentice), "3 of 4, but the commons are only 30 of 190 points");
    assert_eq!(tier(&one_rare), Some(Tier::Expert), "1 of 4, but the legendary one is 160 of 190 points (84 %)");
}

#[test]
fn only_known_progress_with_a_certain_match_makes_a_record() {
    let a = |name: &str, r: Option<f32>, t: Option<i64>| Achievement {
        id: name.into(),
        name: name.into(),
        rarity: r,
        unlocked_at: t,
        icon: Some(format!("/c/{name}.jpg")),
        ..Default::default()
    };
    let mut p = Progress {
        service: Service::RetroAchievements,
        unlocked: 2,
        total: 3,
        list: vec![a("x", Some(50.0), Some(10)), a("y", Some(2.0), Some(20)), a("z", None, None)],
        page_url: None,
        note: None,
        synced: true,
        probable: false,
    };
    let r = Record::of(&p, 99).expect("a record");
    assert_eq!(r.service, Service::RetroAchievements);
    assert_eq!(r.rarity, vec![Some(5_000), Some(200), None]);
    assert_eq!(r.unlocked, vec![Some(10), Some(20), None]);
    assert_eq!(r.built, 99);
    assert_eq!((r.earned(), r.total()), (2, 3));
    // Rarest first, then the newest not named yet.
    assert_eq!(r.shown.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["y", "x"]);
    assert_eq!(r.shown[0].icon.as_deref(), Some("/c/y.jpg"));
    p.synced = false;
    assert_eq!(Record::of(&p, 99), None, "the player's progress isn't known");
    p.synced = true;
    p.probable = true;
    assert_eq!(Record::of(&p, 99), None, "matched by title only: maybe another version");
}

#[test]
fn a_record_names_its_three_rarest_and_then_its_newest() {
    let list: Vec<(Option<f32>, Option<i64>)> = vec![
        (Some(90.0), Some(1)),
        (Some(0.2), Some(2)),
        (Some(3.0), Some(3)),
        (Some(20.0), Some(4)),
        (Some(60.0), Some(5)),
        (None, Some(6)),
        (Some(1.0), None),
        (Some(70.0), Some(7)),
    ];
    let r = rec(Service::Steam, &list);
    let names: Vec<&str> = r.shown.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["A1", "A2", "A3", "A7", "A5", "A4"]);
    assert!(r.shown.iter().all(|s| s.at > 0), "only earned ones are named");
}

#[test]
fn the_card_adds_up_every_included_game() {
    let mut records = HashMap::new();
    // A: 3 of 4 earned (10 + 20 + 160 of 10 + 20 + 160 + 40).
    records.insert(
        1,
        rec(
            Service::Steam,
            &[(Some(50.0), Some(100)), (Some(20.0), Some(200)), (Some(0.5), Some(300)), (Some(10.0), None)],
        ),
    );
    // B: everything earned, rarity unknown (2 × 20).
    records.insert(2, rec(Service::RetroAchievements, &[(None, Some(50)), (None, Some(0))]));
    // C: nothing earned: not on the card.
    records.insert(3, rec(Service::Steam, &[(Some(1.0), None)]));
    // D: left out by the caller (service off / not in the library).
    records.insert(4, rec(Service::Steam, &[(Some(0.1), Some(9))]));
    let c = Card::compute(&records, &|id, _| id != 4);
    assert_eq!(c.points, 190 + 40);
    assert_eq!(c.earned, 5);
    assert_eq!(c.level, Level::of(230));
    assert_eq!(c.level.level, 3, "level 3 starts at 220");
    assert_eq!(c.games.iter().map(|g| (g.id, g.tier)).collect::<Vec<_>>(), [(2, Tier::Grandmaster), (1, Tier::Expert)]);
    assert_eq!(c.games[1].points, 190);
    assert_eq!(c.games[1].possible, 230);
    assert_eq!(c.games[1].last, 300);
    assert_eq!(c.tiers, [0, 0, 0, 1, 0, 1], "A: 190 of 230 points is 83 %, Expert");
    assert_eq!(c.grades, [1, 1, 0, 0, 1]);
    assert_eq!(c.unknown, 2);
    assert_eq!(c.since, Some(50), "an unknown date (0) isn't the first unlock");
    assert_eq!(c.rarest.first().map(|(id, s)| (*id, s.name.as_str())), Some((1, "A2")));
    assert_eq!(c.best_game(), Some(2));
    let none = Card::compute(&HashMap::new(), &|_, _| true);
    assert_eq!((none.points, none.level.level, none.best_game()), (0, 1, None));
}

#[test]
fn card_json_round_trips_and_a_broken_file_reads_as_empty() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load(dir.path()), Saved::default());
    let mut s = Saved { ra_user: "me".into(), level_seen: 7, ..Default::default() };
    s.games.insert(5, rec(Service::Steam, &[(Some(3.25), Some(1)), (None, None)]));
    save(dir.path(), &s);
    assert_eq!(load(dir.path()), s);
    std::fs::write(file(dir.path()), b"{ not json").unwrap();
    assert_eq!(load(dir.path()), Saved::default());
}

// ------------------------------------------------------------------ the card's background pass

mod pass {
    use super::super::collect::{Out, Worker};
    use super::*;
    use crate::achievements::summary::Snapshot;
    use crate::art::net::{HttpResponse, Net};
    use crate::config::AchievementsConfig;
    use crate::scan::vdf::write as bw;
    use crate::test_support::write_file;
    use std::path::PathBuf;
    use std::sync::Arc;

    const APPID: u32 = 620;
    const ACCOUNT: u32 = 101;

    /// Answers Steam's global percentages for APPID; counts the requests.
    #[derive(Default)]
    struct Steam {
        calls: parking_lot::Mutex<Vec<String>>,
    }

    impl Net for Steam {
        fn get(&self, url: &str, _bearer: Option<&str>, _limit: u64) -> Result<HttpResponse, String> {
            self.calls.lock().push(url.to_string());
            let body = r#"{"achievementpercentages":{"achievements":[{"name":"A","percent":"62.5"},{"name":"B","percent":"0.4"},{"name":"C","percent":"7"}]}}"#;
            Ok(HttpResponse { status: 200, body: body.as_bytes().to_vec(), ..Default::default() })
        }
        fn head(&self, _url: &str) -> Result<u16, String> {
            Err("no".into())
        }
    }

    /// A Steam folder with a game of three achievements (A, B, C); A and B earned.
    fn steam_folder(dir: &std::path::Path, library_json: Option<&str>) -> PathBuf {
        let root = dir.join("Steam");
        std::fs::create_dir_all(root.join(format!("userdata/{ACCOUNT}/config"))).unwrap();
        let mut b = Vec::new();
        bw::obj(&mut b, &APPID.to_string());
        bw::obj(&mut b, "stats");
        bw::obj(&mut b, "1");
        bw::str(&mut b, "type", "ACHIEVEMENTS");
        bw::obj(&mut b, "bits");
        for (bit, id) in ["A", "B", "C"].iter().enumerate() {
            bw::obj(&mut b, &bit.to_string());
            bw::str(&mut b, "name", id);
            bw::obj(&mut b, "display");
            bw::obj(&mut b, "name");
            bw::str(&mut b, "english", &format!("Award {id}"));
            bw::end(&mut b);
            bw::end(&mut b);
            bw::end(&mut b);
        }
        for _ in 0..5 {
            bw::end(&mut b);
        }
        write_file(&root.join(format!("appcache/stats/UserGameStatsSchema_{APPID}.bin")), &b);
        let mut u = Vec::new();
        bw::obj(&mut u, "cache");
        bw::obj(&mut u, "1");
        bw::int(&mut u, "data", 0b011);
        bw::obj(&mut u, "AchievementTimes");
        bw::int(&mut u, "0", 1_000);
        bw::int(&mut u, "1", 2_000);
        bw::end(&mut u);
        bw::end(&mut u);
        bw::end(&mut u);
        bw::end(&mut u);
        write_file(&root.join(format!("appcache/stats/UserGameStats_{ACCOUNT}_{APPID}.bin")), &u);
        if let Some(j) = library_json {
            write_file(&root.join(format!("userdata/{ACCOUNT}/config/librarycache/{APPID}.json")), j);
        }
        root
    }

    fn snapshot() -> Snapshot {
        Snapshot { steam: vec![(7, APPID, None)], emu: vec![] }
    }

    fn records(outs: &parking_lot::Mutex<Vec<Out>>) -> Vec<(GameId, Record)> {
        outs.lock()
            .drain(..)
            .flat_map(|o| match o {
                Out::Records { games, .. } => games,
                Out::Loaded(_) | Out::PassDone { .. } => vec![],
            })
            .collect()
    }

    #[test]
    fn steam_rarity_comes_from_the_library_page_cache_without_going_online() {
        let tmp = tempfile::tempdir().unwrap();
        let json = r#"[["achievements",{"version":1,"data":{"vecHighlight":[{"strID":"A","flAchieved":50.0},{"strID":"B","flAchieved":0.5}],"vecUnachieved":[{"strID":"C","flAchieved":12.0}]}}]]"#;
        let root = steam_folder(tmp.path(), Some(json));
        let net = Arc::new(Steam::default());
        let mut w = Worker::new(tmp.path().join("cache"), net.clone(), false);
        w.set(snapshot(), AchievementsConfig::default(), vec![root]);
        let outs = parking_lot::Mutex::new(vec![]);
        assert!(w.pass(&|o| {
            outs.lock().push(o);
            true
        }));
        let got = records(&outs);
        assert_eq!(got.len(), 1);
        let (id, r) = &got[0];
        assert_eq!(*id, 7);
        assert_eq!(r.rarity, vec![Some(5_000), Some(50), Some(1_200)]);
        assert_eq!(r.unlocked, vec![Some(1_000), Some(2_000), None]);
        assert_eq!(r.shown[0].name, "Award B", "the rarest first");
        assert_eq!(w.queued(), 0);
        assert!(net.calls.lock().is_empty(), "everything was on this computer");
        // Nothing changed: nothing sent again.
        assert!(w.pass(&|o| {
            outs.lock().push(o);
            true
        }));
        assert!(records(&outs).is_empty());
    }

    #[test]
    fn a_save_queued_while_the_ui_goes_away_is_still_written() {
        let tmp = tempfile::tempdir().unwrap();
        let json = r#"[["achievements",{"version":1,"data":{"vecHighlight":[{"strID":"A","flAchieved":50.0}],"vecUnachieved":[]}}]]"#;
        let root = steam_folder(tmp.path(), Some(json));
        let cache = tmp.path().join("cache");
        let mut w = Worker::new(cache.clone(), Arc::new(Steam::default()), false);
        w.set(snapshot(), AchievementsConfig::default(), vec![root]);
        let (tx, rx) = crossbeam_channel::unbounded();
        tx.send(super::super::collect::Cmd::Library(Arc::new(snapshot()))).unwrap();
        let last = Saved { level_seen: 42, ..Default::default() };
        // The UI stops the card while the pass sends its records: it queues its last save and is
        // gone (that send fails).
        let tx = parking_lot::Mutex::new(Some(tx));
        w.run(&rx, &|o| match o {
            Out::Loaded(_) => true,
            _ => {
                if let Some(tx) = tx.lock().take() {
                    tx.send(super::super::collect::Cmd::Save(last.clone())).unwrap();
                }
                false
            }
        });
        assert_eq!(load(&cache).level_seen, 42);
    }

    #[test]
    fn missing_steam_rarity_is_asked_once_and_kept_a_month() {
        let tmp = tempfile::tempdir().unwrap();
        let root = steam_folder(tmp.path(), None);
        let net = Arc::new(Steam::default());
        let cache = tmp.path().join("cache");
        let mut w = Worker::new(cache.clone(), net.clone(), false);
        w.set(snapshot(), AchievementsConfig::default(), vec![root.clone()]);
        let outs = parking_lot::Mutex::new(vec![]);
        let send = |o| {
            outs.lock().push(o);
            true
        };
        w.pass(&send);
        let first = records(&outs);
        assert_eq!(first[0].1.rarity, vec![None, None, None], "shown at once, scored as uncommon");
        assert!(net.calls.lock().is_empty(), "the pass itself never asks");
        assert_eq!(w.queued(), 1);
        w.pass(&send);
        assert_eq!(w.queued(), 1, "asked once, not once per pass");
        w.drain(&send);
        assert_eq!(net.calls.lock().len(), 1);
        assert!(net.calls.lock()[0].contains(&format!("GetGlobalAchievementPercentagesForApp/v2/?gameid={APPID}")));
        w.pass(&send);
        let after = records(&outs);
        assert_eq!(after[0].1.rarity, vec![Some(6_250), Some(40), Some(700)]);
        // A new start (the next session): the saved answer is used, nothing asked.
        let mut w = Worker::new(cache, net.clone(), false);
        w.set(snapshot(), AchievementsConfig::default(), vec![root]);
        w.pass(&send);
        assert_eq!(w.queued(), 0);
        assert_eq!(net.calls.lock().len(), 1);
    }

    #[test]
    fn screenshot_runs_and_switched_off_services_never_ask() {
        let tmp = tempfile::tempdir().unwrap();
        let root = steam_folder(tmp.path(), None);
        let net = Arc::new(Steam::default());
        let mut w = Worker::new(tmp.path().join("cache"), net.clone(), true);
        w.set(snapshot(), AchievementsConfig::default(), vec![root.clone()]);
        let outs = parking_lot::Mutex::new(vec![]);
        let send = |o| {
            outs.lock().push(o);
            true
        };
        w.pass(&send);
        assert_eq!(records(&outs).len(), 1, "the files still count");
        assert_eq!(w.queued(), 0, "but nothing is asked online");
        let mut w = Worker::new(tmp.path().join("cache2"), net.clone(), false);
        w.set(snapshot(), AchievementsConfig { steam: false, ..Default::default() }, vec![root.clone()]);
        w.pass(&send);
        assert!(records(&outs).is_empty());
        let mut w = Worker::new(tmp.path().join("cache3"), net.clone(), false);
        w.set(snapshot(), AchievementsConfig { show: false, ..Default::default() }, vec![root]);
        w.pass(&send);
        assert!(records(&outs).is_empty());
        assert!(net.calls.lock().is_empty());
    }
}

#[test]
fn the_card_is_off_until_the_player_turns_it_on() {
    let off = CardConfig::default();
    assert!(!off.show);
    assert!(off.is_default(), "nothing about the card is written to config.toml until it changes");
    let on: CardConfig = toml::from_str("show = true").unwrap();
    assert!(on.show && !on.is_default(), "turned on, it is kept");
    assert_eq!(CardConfig { show: true, ..CardConfig::default() }, on);
}
