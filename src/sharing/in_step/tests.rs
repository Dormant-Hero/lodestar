use super::*;
use crate::db::steps::Field;
use crate::model::EmuRef;
use crate::sharing::identity::Identity;
use serde_json::json;

fn key() -> PublicKey {
    Identity::read(&Identity::new_key().unwrap()).unwrap().public()
}

fn game(id: GameId, name: &str) -> Game {
    let mut g = Game::blank(name);
    (g.id, g.source, g.installed, g.source_id) = (id, Source::Manual, true, format!("manual-{id}"));
    g
}

/// The game `theirs` of the PC `of`, listed here as `id`.
fn listed(id: GameId, name: &str, of: &PublicKey, theirs: GameId) -> Game {
    Game { source: Source::Paired, installed: false, source_id: source_id(of, theirs), ..game(id, name) }
}

fn fav(at: i64) -> Kept {
    Kept { at, ..Kept::before(Value::Favourite(true)) }
}

fn favs(ids: &[GameId]) -> Values {
    ids.iter().map(|id| (*id, BTreeMap::from([(Field::Favourite, fav(7))]))).collect()
}

fn collection(id: u64, name: &str) -> SharedCollection {
    SharedCollection { id, ids: vec![format!("{id:032x}")], name: name.into(), at: 3, gone: false }
}

/// Over the wire and back.
fn sent(parts: Vec<Part>) -> Vec<Part> {
    serde_json::from_slice(&serde_json::to_vec(&parts).unwrap()).unwrap()
}

/// The games here that get something.
fn heard(parts: &[Part], games: &[Game], from: &PublicKey, picked: &[(GameId, Option<GameId>)]) -> Vec<GameId> {
    let mut ids: Vec<_> = hear(parts, &Here { games, from, picked }).theirs.values.into_iter().map(|v| v.0).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn what_is_said_is_heard_by_the_games_here() {
    let (desk, lap) = (key(), key());
    let there = [game(1, "Quest"), game(2, "Racer"), Game { hidden: true, ..game(3, "Secret") }];
    let mut values = favs(&[1, 3]);
    values.get_mut(&1).unwrap().insert(Field::In(5), Kept::before(Value::Within(true)));
    values.insert(2, BTreeMap::from([(Field::In(4), Kept::before(Value::Within(false)))]));
    let gone = SharedCollection { gone: true, ..collection(4, "Old") };
    let parts = sent(say(&there, &values, &[gone, collection(5, "Sofa")], &lap));
    assert!(!format!("{parts:?}").contains("Secret"), "nothing of a hidden game");
    assert_eq!(parts.len(), 4, "a collection, one that isn't told of, and two games");

    let here = [game(11, "Racer"), game(12, "quest"), game(13, "Secret")];
    let theirs = hear(&parts, &Here { games: &here, from: &desk, picked: &[] }).theirs;
    assert_eq!(theirs.collections, [TheirCollection { ids: vec![format!("{:032x}", 5)], name: "Sofa".into(), at: 3 }]);
    let within = (12, TheirField::In(0), Kept::before(Value::Within(true)));
    assert_eq!(theirs.values, [(12, TheirField::Its(Field::Favourite), fav(7)), within]);
}

/// A game that only one of the two has is listed on the other one: a star given there is one of the game itself.
#[test]
fn a_listed_game_is_the_game_itself() {
    let (desk, lap, tower) = (key(), key(), key());
    let at_desk = [game(1, "Quest"), game(2, "Quest")];
    let at_lap = [listed(21, "Quest", &desk, 2), listed(22, "Racer", &tower, 1), listed(23, "Quest", &desk, 1)];
    let parts = sent(say(&at_lap, &favs(&[21, 22]), &[], &desk));
    assert_eq!(parts.len(), 1, "of another PC's, and one without anything, it has nothing to say");
    assert_eq!(heard(&parts, &at_desk, &lap, &[]), [2]);
    // … and the other way.
    let parts = sent(say(&at_desk, &favs(&[1]), &[], &lap));
    assert_eq!(heard(&parts, &at_lap, &desk, &[]), [23]);
}

#[test]
fn only_a_game_that_is_surely_the_same_gets_anything() {
    let (desk, lap) = (key(), key());
    let two = [game(1, "Quest"), game(2, "Quest"), game(3, "Racer")];
    let parts = sent(say(&two, &favs(&[1, 3]), &[], &lap));
    let here = [game(11, "Quest"), game(12, "Racer")];
    assert_eq!(heard(&parts, &here, &desk, &[]), [12], "one of two");
    assert_eq!(heard(&parts, &here, &desk, &[(11, Some(1))]), [11, 12], "the player said which");
    assert_eq!(heard(&parts, &here, &desk, &[(11, Some(1)), (12, None)]), [11], "… or that it is none");
    // The Linux version there, the Windows version here.
    let linux = [Game { platform: Some("linux".into()), ..game(1, "Quest") }];
    let windows = [Game { platform: Some("windows".into()), ..game(11, "Quest") }];
    assert_eq!(heard(&sent(say(&linux, &favs(&[1]), &[], &lap)), &windows, &desk, &[]), [11]);
    // The same name on another console.
    let on = |g: Game, console: &str| Game {
        source: Source::Emulator,
        emu: Some(EmuRef { platform: console.into(), ..Default::default() }),
        ..g
    };
    let parts = sent(say(&[on(game(1, "Quest"), "sega_dreamcast")], &favs(&[1]), &[], &lap));
    assert_eq!(heard(&parts, &[on(game(11, "Quest"), "nintendo_switch")], &desk, &[]), Vec::<GameId>::new());
    assert_eq!(heard(&parts, &[on(game(11, "Quest"), "sega_dreamcast")], &desk, &[]), [11]);
}

/// From a newer Lodestar, or one that isn't one: what doesn't fit is left out, and the rest counts.
#[test]
fn what_doesnt_fit_is_left_out() {
    let told = json!({"id": 1, "name": "Quest", "source": "manual", "installed": true});
    let id = "0".repeat(32);
    let fine = json!({"value": {"is": "favourite", "of": true}, "at": 5});
    let one = |value: serde_json::Value| -> Vec<(TheirField, Kept)> {
        let parts = json!([
            {"is": "collection", "ids": [id], "name": "a\u{202e}b", "at": 1},
            {"is": "mood", "of": [1, 2]},
            {"is": "collection", "ids": [id], "name": " Sofa ", "at": HERE_ONLY},
            {"is": "game", "told": told, "values": [value], "within": [[1, fine], [0, value], [9, value], [1, value]]}
        ]);
        let parts: Vec<Part> = serde_json::from_value(parts).unwrap();
        let here = hear(&parts, &Here { games: &[game(11, "Quest")], from: &key(), picked: &[] }).theirs;
        let all: Vec<_> = here.collections.iter().map(|c| (c.name.as_str(), c.at)).collect();
        assert_eq!(all, [("Sofa", HERE_ONLY)]);
        here.values.into_iter().map(|v| (v.1, v.2)).collect()
    };
    let favourite = Kept { at: 5, ..Kept::before(Value::Favourite(true)) };
    assert_eq!(one(fine.clone()), [(TheirField::Its(Field::Favourite), favourite)]);
    let within = Kept { at: 5, ..Kept::before(Value::Within(true)) };
    assert_eq!(one(json!({"value": {"is": "within", "of": true}, "at": 5})), [(TheirField::In(0), within)]);
    let long = "x".repeat(64 * 1024 + 1);
    let many: Vec<String> = (0..=200).map(|n| n.to_string()).collect();
    let after: Vec<(i64, u32)> = (0..201).map(|n| (0, n)).collect();
    for bad in [
        json!(7),
        json!({"value": {"is": "mood", "of": 7}, "at": 5}),
        json!({"value": {"is": "favourite", "of": "yes"}, "at": 5}),
        json!({"value": {"is": "favourite", "of": true}, "at": -1}),
        json!({"value": {"is": "favourite", "of": true}, "at": i64::MAX}),
        json!({"value": {"is": "completion", "of": "dreamt_of"}, "at": 5}),
        json!({"value": {"is": "stars", "of": 6}, "at": 5}),
        json!({"value": {"is": "score", "of": 101}, "at": 5}),
        json!({"value": {"is": "tags", "of": [""]}, "at": 5}),
        json!({"value": {"is": "tags", "of": ["two\nlines"]}, "at": 5}),
        json!({"value": {"is": "tags", "of": many}, "at": 5}),
        json!({"value": {"is": "tags", "of": ["RP\u{200b}G"]}, "at": 5}),
        json!({"value": {"is": "notes", "of": long}, "at": 5}),
        json!({"value": {"is": "notes", "of": "\u{1b}[2J"}, "at": 5}),
        json!({"value": {"is": "notes", "of": "x"}, "at": 5, "after": after}),
        json!({"value": {"is": "notes", "of": "x"}, "at": 5, "after": [[6, 1]]}),
    ] {
        assert_eq!(one(bad.clone()), [], "{}", bad.to_string().chars().take(80).collect::<String>());
    }
    assert_eq!(
        one(json!({"value": {"is": "notes", "of": "One\n\tTwo ❤️\u{ad}"}, "at": 5, "after": [[4, 1]]})).len(),
        1
    );
    assert_eq!(one(json!({"value": {"is": "tags", "of": ["❤️"]}, "at": 5})).len(), 1);
}

/// A collection is told of by its name, and that can say what is hidden.
#[test]
fn a_collection_of_hidden_games_is_hidden_too() {
    let there = [game(1, "Quest"), Game { hidden: true, ..game(2, "Secret") }];
    let within = |ids: &[u64]| ids.iter().map(|id| (Field::In(*id), Kept::before(Value::Within(true)))).collect();
    // (Game 3 is marked as none: it isn't among them.)
    let values: Values = [(1, within(&[5])), (2, within(&[5, 6])), (3, within(&[7]))].into();
    let all = [collection(5, "Both"), collection(6, "Not for all"), collection(7, "Tools"), collection(8, "Empty")];
    let named = |p: Part| if let Part::Collection { name, .. } = p { Some(name) } else { None };
    let told: Vec<_> = say(&there, &values, &all, &key()).into_iter().filter_map(named).collect();
    assert_eq!(told, ["Both", "Empty"]);
    // (That it knows them is said, without a name.)
    let parts = sent(say(&there, &values, &all, &key()));
    let heard = super::hear(&parts, &Here { games: &[], from: &key(), picked: &[] });
    assert_eq!(heard.theirs.untold, [&all[1], &all[2]].iter().flat_map(|c| c.ids.clone()).collect());
}

/// The Linux version there, and two entries of the Windows version here: neither is it for sure.
#[test]
fn one_of_two_other_versions_is_none() {
    let (desk, lap) = (key(), key());
    let on = |g: Game, os: &str| Game { platform: Some(os.into()), ..g };
    let parts = sent(say(&[on(game(1, "Quest"), "linux")], &favs(&[1]), &[], &lap));
    let two = [on(game(11, "Quest"), "windows"), on(game(12, "Quest"), "windows")];
    for _ in 0..20 {
        assert_eq!(heard(&parts, &two, &desk, &[]), Vec::<GameId>::new());
    }
    assert_eq!(heard(&parts, &two, &desk, &[(12, Some(1))]), [12]);
}

/// Twice the same game, or a number that isn't one here: the first counts, and nothing else is touched.
#[test]
fn a_game_that_is_told_twice_counts_once() {
    let (desk, lap) = (key(), key());
    let mut parts = say(&[game(1, "Quest")], &favs(&[1]), &[], &lap);
    let Part::Game(first) = parts[0].clone() else { unreachable!() };
    parts.push(Part::Game(OfGame { yours: Some(11), ..first.clone() }));
    parts.push(Part::Game(OfGame { yours: Some(99), ..first }));
    let here = [game(11, "Quest"), game(12, "Racer")];
    assert_eq!(heard(&parts, &here, &desk, &[]), [11]);
}

/// Each PC tells what it counted itself, and a figure that can't be isn't believed.
#[test]
fn the_play_time_is_told_as_it_was_counted() {
    let (desk, lap) = (key(), key());
    let day = now_unix() - 24 * 3600;
    let more = |secs| Counted { secs, last: Some(day), ..Default::default() };
    let on = |secs| crate::model::OnPc { pc: "Tower".into(), counted: more(secs), same_secs: 0, same_count: 0 };
    let played = |g: Game, secs| Game { playtime_secs: secs, play_count: 3, last_played: Some(day), added: 9, ..g };
    let there = [Game { elsewhere: vec![on(50)], ..played(game(1, "Quest"), 100) }, game(2, "Racer")];
    let here = [game(11, "Quest"), game(12, "Racer")];
    let hear = |parts: &[Part]| super::hear(parts, &Here { games: &here, from: &desk, picked: &[] }).played;
    let parts = sent(say(&there, &Values::new(), &[], &lap));
    let quest = Counted { secs: 100, count: 3, last: Some(day), counter: None, added: 9 };
    assert_eq!(hear(&parts), Played { games: vec![(11, 1, quest.clone())], told: [1, 2].into() });
    let year = 365 * 24 * 3600;
    let one = |g: Game| hear(&sent(say(&[g], &Values::new(), &[], &lap))).games.pop().map(|p| p.2);
    assert_eq!(one(played(game(1, "Quest"), u64::MAX)), None, "more than there is");
    // By a clock that is wrong: the day can't be, and the hours are as good as any.
    let at = |t| one(Game { last_played: Some(t), ..played(game(1, "Quest"), 5) }).unwrap();
    assert_eq!((at(5).secs, at(5).last), (5, None));
    let ahead = at(now_unix() + year);
    assert!(ahead.secs == 5 && ahead.last.is_some_and(|t| t <= now_unix() && t > day));
}
