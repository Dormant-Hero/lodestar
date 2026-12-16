//! Folding one row into another: what the user set on either row stays.

use super::*;
use crate::db::Db;
use crate::model::{GameId, ScannedGame, Source};

/// The library an older version left: one game listed by Steam and again by Lutris.
fn two_copies() -> (Db, GameId, GameId) {
    let db = {
        let mut db = Db::open_memory().unwrap();
        let scan = [ScannedGame::new(Source::Steam, "100", "Hades"), ScannedGame::new(Source::Lutris, "8", "Hades")];
        db.merge_scan(&scan, &[Source::Steam, Source::Lutris]).unwrap();
        db
    };
    let all = db.load_all().unwrap();
    let id = |s: Source| all.iter().find(|g| g.source == s).unwrap().id;
    let (steam, lutris) = (id(Source::Steam), id(Source::Lutris));
    (db, steam, lutris)
}

fn hidden(db: &Db, id: GameId) -> bool {
    db.get(id).unwrap().unwrap().hidden
}

/// The user tidied the two copies by hiding the Steam one: the game they kept in view stays in
/// view when the Lutris copy folds into the Steam game.
#[test]
fn a_row_in_view_brings_the_hidden_game_back_into_view() {
    let (db, steam, lutris) = two_copies();
    db.set_hidden(steam, true).unwrap();
    db.set_favorite(lutris, true).unwrap();
    fold_same_hours(&db.conn, lutris, steam).unwrap();
    assert!(db.get(lutris).unwrap().is_none());
    assert!(!hidden(&db, steam));
    assert!(db.get(steam).unwrap().unwrap().favorite);
}

/// Hiding the extra copy doesn't hide the game, and a game both copies of which were hidden stays
/// hidden.
#[test]
fn hidden_rows_fold_as_the_user_left_them() {
    let (db, steam, lutris) = two_copies();
    db.set_hidden(lutris, true).unwrap();
    fold_shortcut(&db.conn, lutris, steam).unwrap();
    assert!(!hidden(&db, steam));

    let (db, steam, lutris) = two_copies();
    db.set_hidden(steam, true).unwrap();
    fold_shortcut(&db.conn, lutris, steam).unwrap();
    assert!(!hidden(&db, steam), "the user kept the game in view through the shortcut");

    let (db, steam, lutris) = two_copies();
    db.set_hidden_many(&[steam, lutris], true).unwrap();
    fold_shortcut(&db.conn, lutris, steam).unwrap();
    assert!(hidden(&db, steam));
}

/// A game an add-on claims again: the row that came back while the add-on didn't claim it was in
/// view because the scan listed it again, so the add-on game stays as the user left it.
#[test]
fn a_game_claimed_again_stays_hidden_or_in_view() {
    let (db, addon, back) = two_copies();
    db.set_hidden(addon, true).unwrap();
    fold_claimed(&db.conn, back, addon).unwrap();
    assert!(hidden(&db, addon), "the user hid the add-on game");

    let (db, addon, back) = two_copies();
    db.set_hidden(back, true).unwrap();
    fold_claimed(&db.conn, back, addon).unwrap();
    assert!(!hidden(&db, addon), "hiding the row that came back tidied the list");
}

/// A game that takes the place of a row the user hid (a RomM game downloaded, a game an add-on
/// claims) starts out hidden, so the game stays hidden; one in view stays in view.
#[test]
fn a_game_taking_a_hidden_rows_place_stays_hidden() {
    let place = |hide: bool| {
        let mut db = Db::open_memory().unwrap();
        db.merge_scan(&[ScannedGame::new(Source::Romm, "7", "Hades")], &[Source::Romm]).unwrap();
        let romm = db.load_all().unwrap()[0].id;
        db.set_hidden(romm, hide).unwrap();
        let mut on_disk = ScannedGame::new(Source::Addon, "files/hades", "Hades");
        on_disk.absorbs = vec![(Source::Romm, "7".into())];
        db.merge_scan(&[on_disk], &[Source::Addon]).unwrap();
        let all = db.load_all().unwrap();
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].hidden
    };
    assert!(place(true));
    assert!(!place(false));
}

/// The user hid an emulated game that RomM also has. While its ROM is deleted, RomM's entry is
/// listed as a game of its own; once the ROM is downloaded again, the game is still hidden.
#[test]
fn a_hidden_game_stays_hidden_after_a_romm_download() {
    let mut db = Db::open_memory().unwrap();
    let ok = [Source::Emulator, Source::Romm];
    let other = ScannedGame::new(Source::Emulator, "other", "Other");
    let mut rom = ScannedGame::new(Source::Emulator, "rom1", "Hades");
    rom.absorbs = vec![(Source::Romm, "7".into())];
    db.merge_scan(&[rom.clone(), other.clone()], &ok).unwrap();
    let id = |db: &Db, s: Source| db.load_all().unwrap().iter().find(|g| g.source == s).map(|g| g.id);
    let emu = id(&db, Source::Emulator).unwrap();
    db.set_hidden(emu, true).unwrap();

    db.merge_scan(&[ScannedGame::new(Source::Romm, "7", "Hades"), other.clone()], &ok).unwrap();
    assert!(id(&db, Source::Romm).is_some(), "RomM's entry is listed while the ROM is gone");
    db.merge_scan(&[rom, other], &ok).unwrap();
    assert_eq!(id(&db, Source::Romm), None, "RomM's row folded into the emulated game");
    assert!(hidden(&db, emu));
}

/// A game the user hid starts claiming a game in view (an add-on's first claim): it stays hidden,
/// and the game it claims goes with it.
#[test]
fn a_hidden_addon_game_stays_hidden_when_it_claims_a_game() {
    let mut db = Db::open_memory().unwrap();
    let ok = [Source::Addon, Source::Steam];
    let mut addon = ScannedGame::new(Source::Addon, "a:x", "Hades");
    db.merge_scan(&[addon.clone(), ScannedGame::new(Source::Steam, "100", "Hades")], &ok).unwrap();
    let all = db.load_all().unwrap();
    let id = all.iter().find(|g| g.source == Source::Addon).unwrap().id;
    db.set_hidden(id, true).unwrap();
    addon.absorbs = vec![(Source::Steam, "100".into())];
    db.merge_scan(&[addon], &ok).unwrap();
    let all = db.load_all().unwrap();
    assert_eq!(all.iter().map(|g| g.id).collect::<Vec<_>>(), [id], "{all:?}");
    assert!(hidden(&db, id));
}

fn link(name: &str) -> crate::model::GameLink {
    crate::model::GameLink { name: name.into(), url: format!("https://example.com/{name}") }
}

/// Both copies were edited: each field the copy that stays left empty is filled from the other,
/// the copy that stays keeps its own value where both set one, notes are joined and links,
/// actions and game options take both copies' entries.
#[test]
fn edits_on_both_rows_merge_field_by_field() {
    use crate::game_options::Tri;
    use crate::model::{CompletionStatus, GameAction, UserEdits};
    let (db, steam, lutris) = two_copies();
    let mut mine = UserEdits {
        completion: Some(CompletionStatus::Playing),
        developer: Some("Supergiant Games".into()),
        notes: "Beat Hades once.".into(),
        links: vec![link("wiki")],
        ..Default::default()
    };
    mine.game_options.mangohud = Tri::On;
    mine.game_options.layers.insert("vkBasalt".into(), Tri::Off);
    db.set_edits(steam, &mine).unwrap();
    let mut theirs = UserEdits {
        developer: Some("Supergiant".into()),
        publisher: Some("Supergiant Games".into()),
        notes: "Heat 8 build: Stygian Blade.".into(),
        links: vec![link("wiki"), link("guide")],
        actions: vec![GameAction { name: "Mods".into(), path: "/opt/hades-mods".into(), ..Default::default() }],
        ..Default::default()
    };
    theirs.game_options.gamemode = Tri::On;
    theirs.game_options.mangohud = Tri::Off;
    theirs.game_options.layers.insert("lsfg".into(), Tri::On);
    theirs.scripts.before_start = "mod-loader --sync".into();
    db.set_edits(lutris, &theirs).unwrap();

    fold_same_hours(&db.conn, lutris, steam).unwrap();
    let e = db.get(steam).unwrap().unwrap().edits;
    assert_eq!(e.completion, Some(CompletionStatus::Playing));
    assert_eq!(e.developer.as_deref(), Some("Supergiant Games"), "the copy that stays keeps its own");
    assert_eq!(e.publisher.as_deref(), Some("Supergiant Games"));
    assert_eq!(e.notes, "Beat Hades once.\n\nHeat 8 build: Stygian Blade.");
    assert_eq!(e.links, [link("wiki"), link("guide")]);
    assert_eq!(e.actions.len(), 1);
    assert_eq!((e.game_options.mangohud, e.game_options.gamemode), (Tri::On, Tri::On));
    assert_eq!(e.game_options.layers.get("vkBasalt"), Some(&Tri::Off));
    assert_eq!(e.game_options.layers.get("lsfg"), Some(&Tri::On));
    assert_eq!(e.scripts.before_start, "mod-loader --sync");
}

/// The same note on both copies (or one holding the other) is kept once.
#[test]
fn notes_are_kept_once() {
    use crate::model::UserEdits;
    let notes = |a: &str, b: &str| {
        let (db, steam, lutris) = two_copies();
        db.set_edits(steam, &UserEdits { notes: a.into(), ..Default::default() }).unwrap();
        db.set_edits(lutris, &UserEdits { notes: b.into(), ..Default::default() }).unwrap();
        fold_into(&db.conn, lutris, steam).unwrap();
        db.get(steam).unwrap().unwrap().edits.notes
    };
    assert_eq!(notes("Heat 8.", "Heat 8."), "Heat 8.");
    assert_eq!(notes("Heat 8.", "Heat 8. Next: Heat 10."), "Heat 8. Next: Heat 10.");
    assert_eq!(notes("Heat 8. Next: Heat 10.", "Heat 8."), "Heat 8. Next: Heat 10.");
}

/// Own pictures on both copies: the copy that stays keeps its own and gets the other's for the
/// slots it has none in.
#[test]
fn own_pictures_fill_the_empty_slots() {
    use crate::model::Art;
    let (db, steam, lutris) = two_copies();
    db.set_user_art(steam, &Art { cover: Some("/art/user/1/cover.png".into()), ..Default::default() }).unwrap();
    db.set_user_art(
        lutris,
        &Art {
            cover: Some("/art/user/2/cover.png".into()),
            hero: Some("/art/user/2/hero.png".into()),
            ..Default::default()
        },
    )
    .unwrap();
    fold_into(&db.conn, lutris, steam).unwrap();
    let art = db.user_art(steam).unwrap();
    assert_eq!(art.cover.as_deref(), Some(std::path::Path::new("/art/user/1/cover.png")));
    assert_eq!(art.hero.as_deref(), Some(std::path::Path::new("/art/user/2/hero.png")));
}

/// "Always use this" names an action by its place: after the merge it still starts the same
/// action, and the copy that stays keeps its own choice.
#[test]
fn always_use_this_keeps_starting_the_same_action() {
    use crate::model::{GameAction, PlayChoice, UserEdits};
    let action = |name: &str, path: &str| GameAction { name: name.into(), path: path.into(), ..Default::default() };
    let choice = |i: usize, name: &str| PlayChoice { action: Some(i), action_name: name.into(), ..Default::default() };
    let fold = |mine: UserEdits, theirs: UserEdits| {
        let (db, steam, lutris) = two_copies();
        db.set_edits(steam, &mine).unwrap();
        db.set_edits(lutris, &theirs).unwrap();
        fold_into(&db.conn, lutris, steam).unwrap();
        db.get(steam).unwrap().unwrap().edits
    };
    // Both copies have a "Modded" action; the Lutris copy's choice goes on starting its own.
    let e = fold(
        UserEdits { actions: vec![action("Modded", "/steam/mod.sh")], ..Default::default() },
        UserEdits {
            actions: vec![action("Modded", "/lutris/mod.sh")],
            play_default: Some(choice(0, "Modded")),
            ..Default::default()
        },
    );
    let c = e.play_default.unwrap();
    assert_eq!(c, choice(1, "Modded"));
    assert_eq!(e.actions[1].path, "/lutris/mod.sh");

    // The same action on both copies, at another place: the choice follows it.
    let e = fold(
        UserEdits { actions: vec![action("Mods", "/mods.sh")], ..Default::default() },
        UserEdits {
            actions: vec![action("Tools", "/tools.sh"), action("Mods", "/mods.sh")],
            play_default: Some(choice(1, "Mods")),
            ..Default::default()
        },
    );
    assert_eq!(e.play_default, Some(choice(0, "Mods")));

    // The copy that stays has its own choice: it stays.
    let e = fold(
        UserEdits {
            actions: vec![action("Modded", "/steam/mod.sh")],
            play_default: Some(choice(0, "Modded")),
            ..Default::default()
        },
        UserEdits {
            actions: vec![action("Vanilla", "/lutris/vanilla.sh")],
            play_default: Some(choice(0, "Vanilla")),
            ..Default::default()
        },
    );
    assert_eq!(e.play_default, Some(choice(0, "Modded")));
    assert_eq!(e.actions[0].path, "/steam/mod.sh");
}

/// A logo's place and a background's crop move only with the picture they were made for: never
/// onto the other copy's own picture.
#[test]
fn a_crop_moves_only_with_its_picture() {
    use crate::model::{Art, BackgroundPlacement, LogoPlacement, UserEdits};
    let crop = BackgroundPlacement { x: 0.25, y: 0.75, zoom: 2.0 };
    let place = LogoPlacement { cx: 0.3, cy: 0.6, h: 0.2 };
    let pic = |p: &str| Some(std::path::PathBuf::from(p));
    let fold = |mine: Art, my_edits: UserEdits| {
        let (db, steam, lutris) = two_copies();
        db.set_user_art(steam, &mine).unwrap();
        db.set_edits(steam, &my_edits).unwrap();
        db.set_user_art(
            lutris,
            &Art { hero: pic("/art/user/2/hero.png"), logo: pic("/art/user/2/logo.png"), ..Default::default() },
        )
        .unwrap();
        let theirs = UserEdits {
            background_placement: Some(crop),
            logo_placement: Some(place),
            logo_hidden: true,
            ..Default::default()
        };
        db.set_edits(lutris, &theirs).unwrap();
        fold_into(&db.conn, lutris, steam).unwrap();
        db.get(steam).unwrap().unwrap().edits
    };
    let notes = UserEdits { notes: "mine".into(), ..Default::default() };

    // The Steam copy has a background and a logo of its own: the Lutris copy's crop and logo
    // place stay with the Lutris copy's pictures.
    let own = Art { hero: pic("/art/user/1/hero.png"), logo: pic("/art/user/1/logo.png"), ..Default::default() };
    for my_edits in [notes.clone(), UserEdits::default()] {
        let e = fold(own.clone(), my_edits);
        assert_eq!((e.background_placement, e.logo_placement, e.logo_hidden), (None, None, false));
    }

    // Only a logo of its own: the crop moves with the background it was made for.
    let e = fold(Art { logo: pic("/art/user/1/logo.png"), ..Default::default() }, notes.clone());
    assert_eq!((e.background_placement, e.logo_placement, e.logo_hidden), (Some(crop), None, false));

    // No pictures of its own: both move with theirs.
    let e = fold(Art::default(), notes);
    assert_eq!((e.background_placement, e.logo_placement, e.logo_hidden), (Some(crop), Some(place), true));
    assert_eq!(e.notes, "mine");
}

/// Where both copies have their own name, rating or launch settings, the copy that stays keeps
/// its own and the log names those settings, never their values.
#[test]
fn settings_both_copies_set_are_named() {
    let (db, steam, lutris) = two_copies();
    db.conn
        .execute_batch(&format!(
            "UPDATE games SET user_name = 'Hades (Steam)', user_rating = 90, controller_override = 'pad' WHERE id = {steam};
             UPDATE games SET user_name = 'Hades (Lutris)', user_rating = 90, controller_override = 'kbd',
                 launch_override_json = '{{}}' WHERE id = {lutris};"
        ))
        .unwrap();
    let kept = kept_settings(&read(&db.conn, steam).unwrap(), &read(&db.conn, lutris).unwrap());
    assert_eq!(kept, ["user_name", "controller_override"]);
    fold_into(&db.conn, lutris, steam).unwrap();
    assert_eq!(db.get(steam).unwrap().unwrap().user_name.as_deref(), Some("Hades (Steam)"));
}
