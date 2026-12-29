use super::super::games::tests::{QUEST, rom_here};
use super::super::saves::tests::{GAMES, Two, pc};
use super::*;
use crate::model::ScannedGame;
use crate::sharing::copy::list::{Entry, What};
use crate::sharing::service::Listed;

/// A Steam game, in the library of `st`.
fn steam(st: &mut AppState, games: &[(&str, &str, bool)]) {
    let game = |(app, name, installed): &(&str, &str, bool)| {
        let mut g = ScannedGame::new(Source::Steam, *app, *name);
        g.installed = *installed;
        g
    };
    st.db.merge_scan(&games.iter().map(game).collect::<Vec<_>>(), &[Source::Steam]).unwrap();
    st.reload_library();
}

#[test]
fn each_game_says_what_can_be_done_with_it() {
    let mut t = Two::new(GAMES, &GAMES[..1]);
    rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    steam(
        &mut t.desk,
        &[("10", "Ours", true), ("20", "Theirs", true), ("40", "On both", true), ("30", "Not installed there", false)],
    );
    steam(&mut t.lap, &[("10", "Ours", false), ("40", "Another name", true)]);
    let (desk, lap) = (pc(&t.lap), pc(&t.desk).id);
    let look = |t: &mut Two| {
        t.lap.look_at_games(desk.id);
        t.until(|t| !matches!(t.lap.sharing.copies.shelves[&desk.id], Shelf::Asked(_)));
        t.lap.games_on(desk.id)
    };
    assert!(look(&mut t).is_none());
    let why = t.lap.no_games_line(&desk).unwrap();
    assert!(why.starts_with("Desktop doesn't let this PC copy its games.") && why.contains(GIVES), "{why}");
    t.desk.give_games_to(lap, true);
    let rows = look(&mut t).unwrap();
    assert_eq!(t.lap.no_games_line(&desk), None);
    let of = |name: &str| rows.iter().find(|r| r.game.told.name == name).unwrap();
    assert_eq!(of(QUEST).can, Can::Copy);
    assert!(of(QUEST).line.starts_with("PlayStation"), "{}", of(QUEST).line);
    assert!(matches!(of("Ours").can, Can::Steam(id) if t.lap.library.get(id).unwrap().name == "Ours"));
    assert_eq!(of("Theirs").can, Can::SteamPage(20), "Steam knows whether the account has it");
    assert_eq!(of("On both").can, Can::Here);
    assert_eq!(of("Made-up Quest").can, Can::Here);
    assert_eq!(of("Racer").can, Can::Not("Copying these comes later.".into()));
    assert!(rows.iter().all(|r| r.game.told.name != "Not installed there"));
    let names: Vec<_> = rows.iter().map(|r| r.game.told.name.to_lowercase()).collect();
    assert!(names.is_sorted());
}

fn found(sizes: &[u64], left: &[&str], free: Option<u64>) -> Found {
    let file = |(n, size): (usize, &u64)| Entry {
        path: format!("{n}.bin"),
        what: What::File { size: *size, time: 0, program: false },
    };
    let left = left.iter().map(|l| l.to_string()).collect();
    let listed = Listed { entries: sizes.iter().enumerate().map(file).collect(), left, ..Default::default() };
    Found { listed, pc: false, into: "/home/me/ROMs/psx".into(), free, needs: None }
}

#[test]
fn what_would_come_is_said_in_plain_words() {
    let f = found(&[1 << 20, 1 << 20], &["title.tik"], Some(1 << 30));
    let line = found_line(&f, "/home/me".as_ref());
    assert!(line.starts_with("2 files, ") && line.ends_with("into ~/ROMs/psx"), "{line}");
    let left = left_line(&f, "Desktop").unwrap();
    assert!(left.contains("title.tik") && left.ends_with("The game may not start without it."), "{left}");
    assert!(!left.contains("licence"));
    let both = left_line(&found(&[1], &["a.rap", "DLC.EDAT"], None), "Desktop").unwrap();
    assert_eq!(
        both,
        "Stays on Desktop, as it belongs to that PC: a.rap. Stays on Desktop, as it needs a licence, which Lodestar never \
         copies: DLC.EDAT. The game may not start without it."
    );
    assert_eq!(left_line(&found(&[1], &[], None), "Desktop"), None);
    // Together they don't fit, though each does.
    let big = found(&[700 << 20], &[], Some(2 << 30));
    assert!(!room_line([&big].into_iter()).1);
    assert!(room_line([&big, &big].into_iter()).1);
    // What has to stay free counts, as it does when the copy begins.
    let (line, full) = room_line([&found(&[700 << 20], &[], Some(1 << 30))].into_iter());
    assert!(full && line.contains("have to stay free"), "{line}");
    assert!(!room_line([&found(&[u64::MAX], &[], None)].into_iter()).1);
}

#[test]
fn the_picked_games_are_added_up_as_far_as_known() {
    let line = |sizes: &[Option<u64>]| picked_line(sizes.iter().copied());
    assert!(line(&[]).starts_with("Tick the games"));
    assert_eq!(line(&[None]), "Picked: size not known yet");
    assert!(line(&[Some(5 << 20), Some(3 << 20)]).starts_with("Picked: about 8"));
    assert!(line(&[Some(5 << 20), None]).starts_with("Picked: more than 5"));
    assert!(line(&[Some(u64::MAX), Some(9)]).starts_with("Picked: about"), "a made-up size");
}
