use super::super::games::Rom;
use super::*;

fn game(id: GameId, name: &str) -> Shown {
    let told = Told {
        id,
        name: name.into(),
        source: "manual".into(),
        store_id: None,
        installed: true,
        version: Some("linux".into()),
        rom: None,
    };
    Shown { told, size: None, pc: None, ready: true }
}

fn rom(id: GameId, name: &str, crc: &str) -> Shown {
    let mut g = game(id, name);
    g.told.source = "emulator".into();
    g.told.version = None;
    g.told.rom = Some(Rom { console: "sega_dreamcast".into(), crc: Some(crc.into()), serial: None, region: None });
    g
}

fn told(games: &[Shown]) -> Vec<Told> {
    games.iter().map(|g| g.told.clone()).collect()
}

fn pc(games: &[Shown]) -> Theirs<'_> {
    Theirs { games: games.iter().collect(), ..Default::default() }
}

#[test]
fn a_game_that_is_here_gets_no_entry_whether_it_is_installed_or_not() {
    let mut gone = game(2, "Long Road");
    gone.told.installed = false;
    let here = told(&[game(1, "Paper Maze"), gone]);
    let desk = [game(10, "Paper Maze"), game(20, "Long Road"), game(30, "Lantern Hill")];
    let p = places(&here, &[pc(&desk)]);
    assert_eq!((&p[&(0, 10)], &p[&(0, 20)]), (&Place::Here(1), &Place::Here(2)));
    assert_eq!(p[&(0, 30)], Place::Own);
}

#[test]
fn a_game_that_may_be_one_here_isnt_listed_a_second_time() {
    let here = told(&[rom(1, "Star Garden", "aaaa")]);
    let p = places(&here, &[pc(&[rom(5, "Star Garden", "bbbb")])]);
    assert_eq!(p[&(0, 5)], Place::Maybe(vec![1]));
}

#[test]
fn what_the_player_said_counts() {
    let here = told(&[rom(1, "Star Garden", "aaaa"), game(2, "Quest")]);
    let desk = [rom(5, "Star Garden", "bbbb"), game(6, "Quest: The Beginning")];
    let mut said = pc(&desk);
    said.without.insert(1);
    said.same.insert(6, 2);
    let p = places(&here, &[said]);
    assert_eq!((&p[&(0, 5)], &p[&(0, 6)]), (&Place::Own, &Place::Here(2)));
}

#[test]
fn a_game_that_two_pcs_have_gets_one_entry() {
    // (Each PC numbers its games itself.)
    let desk = [game(1, "Paper Maze"), game(2, "Long Road"), rom(3, "Star Garden", "aaaa")];
    let tower = [game(1, "Long Road"), game(2, "Lantern Hill"), rom(3, "Star Garden", "bbbb")];
    let p = places(&[], &[pc(&desk), pc(&tower)]);
    assert!([1, 2, 3].iter().all(|id| p[&(0, *id)] == Place::Own));
    assert_eq!(p[&(1, 1)], Place::As((0, 2)));
    assert_eq!(p[&(1, 2)], Place::Own);
    assert_eq!(p[&(1, 3)], Place::As((0, 3)), "one that may be it too");
    // A third one's is compared with those of both.
    let p = places(&[], &[pc(&desk), pc(&tower), pc(&tower[..2])]);
    assert_eq!((&p[&(2, 1)], &p[&(2, 2)]), (&Place::As((0, 2)), &Place::As((1, 2))));
}
