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
