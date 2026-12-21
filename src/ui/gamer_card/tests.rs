use super::*;
use crate::achievements::Service;
use crate::achievements::card::{Item, Record};

fn record(list: &[(f32, bool)]) -> Record {
    let items: Vec<Item> = list
        .iter()
        .enumerate()
        .map(|(i, (r, got))| Item {
            name: format!("Award {i}"),
            icon: None,
            rarity: Some(*r),
            unlocked: got.then_some(1_700_000_000 + i as i64),
        })
        .collect();
    Record::build(Service::Steam, &items, 0)
}

#[test]
fn the_card_reads_in_plain_words() {
    let mut records = HashMap::new();
    records.insert(7, record(&[(0.4, true), (50.0, true), (20.0, false)]));
    records.insert(8, record(&[(60.0, true)]));
    let c = Card::compute(&records, &|_, _| true);
    let name = |id: GameId| if id == 7 { "Hollow Depths".to_string() } else { "Other".to_string() };
    let m = Model::of(&c, "Star Pilot", &name, 1_765_000_000);
    assert_eq!(m.name, "Star Pilot");
    assert_eq!(c.points, 160 + 10 + 10);
    assert_eq!(m.level, 2);
    assert_eq!(m.level_line, "Level 2 · 180 points");
    assert_eq!(m.to_next, "40 to level 3");
    assert_eq!(m.facts[0], ("Achievements".to_string(), "3".to_string()));
    assert_eq!(m.facts[1], ("Games".to_string(), "2".to_string()));
    assert_eq!(m.facts[2], ("Grandmaster".to_string(), "1".to_string()));
    assert_eq!(m.rarest, Some(("Award 0".to_string(), "0.4 % · Hollow Depths".to_string())));
    assert!(!m.date.is_empty() && m.date.contains("2025"), "{}", m.date);
    let empty = Model::of(&Card::compute(&HashMap::new(), &|_, _| true), "P", &name, 0);
    assert_eq!((empty.level, empty.rarest.clone()), (1, None));
    assert_eq!(empty.level_line, "Level 1 · 0 points");
}

#[test]
fn shares_of_players_read_with_a_decimal_only_when_small() {
    assert_eq!(percent(0.04), "0.0 %");
    assert_eq!(percent(0.42), "0.4 %");
    assert_eq!(percent(9.96), "10.0 %");
    assert_eq!(percent(12.4), "12 %");
    assert_eq!(percent(100.0), "100 %");
}

#[test]
fn every_style_has_a_label_and_an_unknown_one_falls_back_to_the_first() {
    let ids: Vec<&str> = style_ids().collect();
    assert_eq!(ids.len(), ALL.len());
    for id in &ids {
        assert_eq!(style(id).id, *id);
        assert!(!style(id).label.is_empty());
    }
    assert_eq!(style("no-such-style").id, STYLES[0]);
    // Drawn styles bring art; the game's and the player's picture don't.
    assert!(STYLES.iter().all(|s| style(s).art.is_some()));
    assert!(style(STYLE_GAME).art.is_none() && style(STYLE_PICTURE).art.is_none());
}

#[test]
fn every_drawn_style_renders() {
    for s in ALL.iter() {
        for svg in [s.art, s.frame].into_iter().flatten() {
            let img = rasterize(svg, 240).unwrap_or_else(|| panic!("{} renders", s.id));
            assert_eq!(img.size[0], 240);
            assert_eq!(img.size[1], 128, "{}: the card's shape", s.id);
        }
    }
}

#[test]
fn the_players_picture_is_kept_under_a_fixed_name_by_its_type() {
    let d = std::path::Path::new("/data");
    assert_eq!(picture_target(d, std::path::Path::new("/x/Me.JPG")), PathBuf::from("/data/gamer-card/picture.jpg"));
    assert_eq!(picture_target(d, std::path::Path::new("/x/me.webp")), PathBuf::from("/data/gamer-card/picture.webp"));
    assert_eq!(picture_target(d, std::path::Path::new("/x/me")), PathBuf::from("/data/gamer-card/picture.png"));
}

#[test]
fn made_up_records_give_a_full_card() {
    let games: Vec<crate::model::Game> = (1..=30)
        .map(|i| {
            let mut g = crate::model::Game::blank(&format!("G{i}"));
            g.id = i;
            g
        })
        .collect();
    let c = Card::compute(&fake_records(&games), &|_, _| true);
    assert_eq!(c.games.len(), 30);
    assert!(c.tiers.iter().all(|n| *n > 0), "every tier shows: {:?}", c.tiers);
    assert!(c.grades.iter().all(|n| *n > 0), "every grade shows: {:?}", c.grades);
    assert!(c.level.level > 10);
}
