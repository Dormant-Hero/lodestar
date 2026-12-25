use super::game::{completion_key, source_text};
use super::system::read_battery;
use super::*;
use crate::library::{Collection, CollectionKind};
use std::collections::HashMap;
use std::sync::Arc;

#[test]
fn emulated_games_show_their_console_as_source() {
    let mut g = Game { source: Source::Emulator, ..Game::blank("Okami") };
    assert_eq!(source_text(&g), "Emulators", "no console known");
    for (id, want) in [
        ("sony_playstation2", "PlayStation 2"),
        ("nintendo_gamecube", "GameCube"),
        ("nintendo_64", "Nintendo 64"),
        ("nintendo_nes", "NES"),
    ] {
        if crate::emulation::platforms::by_id(id).is_none() {
            continue;
        }
        g.emu = Some(EmuRef { platform: id.into(), ..Default::default() });
        assert_eq!(source_text(&g), want);
    }
    assert_eq!(source_text(&game()), "Steam");
}

fn game() -> Game {
    Game {
        id: 7,
        source: Source::Steam,
        source_id: "1".into(),
        art: Art { cover: Some("/c/cover.jpg".into()), ..Default::default() },
        meta: Metadata { genres: vec!["Puzzle".into(), "FPS".into()], release_year: Some(2011), ..Default::default() },
        playtime_secs: 3600 * 3,
        last_played: Some(1_700_000_000),
        play_count: 2,
        size_bytes: Some(12 * 1024 * 1024 * 1024),
        favorite: true,
        user_rating: Some(4),
        ..Game::blank("Portal 2")
    }
}

#[test]
fn players_like_es_de() {
    use crate::model::{players_from_features, players_from_steam_categories, players_text};
    assert_eq!(players_text(true, false, 0).as_deref(), Some("1"));
    assert_eq!(players_text(true, true, 4).as_deref(), Some("1-4"));
    assert_eq!(players_text(true, true, 0).as_deref(), Some("1+"));
    assert_eq!(players_text(false, true, 0).as_deref(), Some("2+"));
    assert_eq!(players_text(false, true, 8).as_deref(), Some("2-8"));
    assert_eq!(players_text(false, false, 0), None);
    // Steam: 2 single-player; 1 multi-player, 9 co-op, 24 split screen, 36-39 / 47-49 online / LAN.
    assert_eq!(players_from_steam_categories(&[2, 22, 28]).as_deref(), Some("1"));
    assert_eq!(players_from_steam_categories(&[2, 1, 9]).as_deref(), Some("1+"));
    assert_eq!(players_from_steam_categories(&[49]).as_deref(), Some("2+"));
    assert_eq!(players_from_steam_categories(&[22, 28]), None);
    // IGDB modes already stored as features.
    let f = |v: &[&str]| players_from_features(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(f(&["Single player", "Side view"]).as_deref(), Some("1"));
    assert_eq!(f(&["Single player", "Co-operative", "Split screen"]).as_deref(), Some("1+"));
    assert_eq!(f(&["Massively Multiplayer Online (MMO)"]).as_deref(), Some("2+"));
    assert_eq!(f(&["Third person"]), None);
    // The binding: stored value first, else the features; empty when unknown.
    let mut g = game();
    let b = |g: &Game| Binder::default().with_game(Some(g)).resolve("{game.players}", false).into_owned();
    assert_eq!(b(&g), "");
    g.meta.features = vec!["Single player".into()];
    assert_eq!(b(&g), "1");
    g.meta.players = Some("1-4".into());
    assert_eq!(b(&g), "1-4");
}

/// A source is matched by the name it has today, never by one it had before.
#[test]
fn a_source_is_found_by_its_name_today_only() {
    let g = Game { source: Source::Desktop, ..Game::blank("Doom") };
    let b = Binder::default().with_game(Some(&g));
    assert_eq!(b.resolve("{game.source}", false), "Shortcuts");
    let mut out = vec![];
    b.path_candidates("logos/{game.source}.png", &mut out);
    assert_eq!(out, ["logos/Shortcuts.png"]);
    assert!(b.condition("{game.source} == shortcuts") && !b.condition("{game.source} == Desktop"));
    assert_eq!(b.resolve("{game.sourcekey}", false), "desktop", "the key never changes");
    let item = CollectionItem {
        collection: Collection {
            kind: crate::library::CollectionKind::Source(Source::Desktop),
            name: "Shortcuts".into(),
        },
        name: "Shortcuts".into(),
        count: 1,
        art: Art::default(),
    };
    let mut out = vec![];
    Binder::default().with_collection(Some(&item)).path_candidates("art/{collection.name}.png", &mut out);
    assert_eq!(out, ["art/Shortcuts.png"]);
}

#[test]
fn hero_bound_images_get_the_background_placement() {
    let mut g = game();
    g.art.hero = Some("/c/hero.jpg".into());
    let b = Binder::default().with_game(Some(&g));
    let hero = Path::new("/c/hero.jpg");
    // No placement: the element's own crop.
    assert_eq!(b.image_crop("{art.hero}", &[], hero), None);
    let pl = BackgroundPlacement { x: 0.2, y: 0.9, zoom: 1.5 };
    g.edits.background_placement = Some(pl);
    let b = Binder::default().with_game(Some(&g));
    assert_eq!(b.image_crop("{art.hero}", &[], hero), Some(pl));
    // Through a fallback too; never for other bindings or another picture.
    assert_eq!(b.image_crop("{collection.hero}", &["{art.hero}".into()], hero), Some(pl));
    assert_eq!(b.image_crop("{art.cover}", &[], Path::new("/c/cover.jpg")), None);
    assert_eq!(b.image_crop("{art.hero}", &["{art.cover}".into()], Path::new("/c/cover.jpg")), None);
    // A game without a hero: the cover standing in for its background is cropped.
    g.art.hero = None;
    let b = Binder::default().with_game(Some(&g));
    assert_eq!(b.image_crop("{art.hero}", &["{art.cover}".into()], Path::new("/c/cover.jpg")), Some(pl));
}

/// Classic's details rows: a label shows whenever its value does, also for a game never
/// played (its Last played value reads "Never").
#[test]
fn classic_labels_every_value_it_shows() {
    use crate::theme::model::Element;
    let (_, file) = crate::theme::builtin::all().into_iter().find(|(k, _)| *k == "Classic").unwrap();
    let texts: Vec<(&str, &Element, &str)> = file
        .games
        .elements
        .iter()
        .filter_map(|e| match e {
            Element::Text { common, text, .. } => Some((common.id.as_str(), e, text.as_str())),
            _ => None,
        })
        .collect();
    let never = Game { playtime_secs: 0, last_played: None, ..game() };
    let b = Binder::default().with_game(Some(&never));
    let mut pairs = 0;
    for (id, label, _) in texts.iter().filter(|t| t.0.starts_with("meta_label_")) {
        let value_id = id.replacen("meta_label_", "meta_", 1);
        // Chips ("a | b") drop their empty parts; their label follows the parts' bindings.
        let Some((_, _, value)) = texts.iter().find(|t| t.0 == value_id && !t.2.contains('|')) else { continue };
        pairs += 1;
        if !b.resolve(value, false).trim().is_empty() {
            assert!(b.visible(label.common()), "{id} hidden while {value_id} shows {:?}", b.resolve(value, false));
        }
    }
    assert!(pairs >= 7, "{pairs}");
}

#[test]
fn resolves_bindings() {
    let g = game();
    let c = CollectionItem {
        collection: Collection { kind: CollectionKind::Source(Source::Steam), name: "Steam".into() },
        name: "Steam".into(),
        count: 12,
        art: Art::default(),
    };
    let b = Binder {
        game: Some(&g),
        collection: Some(&c),
        theme_dir: None,
        list: Some((2, 12)),
        section: Some("Sources"),
        focused: false,
        page: false,
        collection_art: None,
        desk: None,
    };
    assert_eq!(b.resolve("{list.countlabel} · {section.name}", false), "12 games · Sources");
    assert_eq!(b.resolve("{game.genrelist}", false), "Puzzle|FPS");
    assert_eq!(b.resolve("{game.name} ({game.year})", false), "Portal 2 (2011)");
    assert_eq!(b.resolve("{game.genre}", false), "Puzzle, FPS");
    assert_eq!(b.resolve("{game.playtime}", false), "3h 0m");
    assert_eq!(b.resolve("{game.rating}", false), "0.8");
    assert_eq!(b.resolve("{game.favorite}", false), "true");
    assert_eq!(b.resolve("{game.lastplayed}", true), "1700000000");
    assert_eq!(b.resolve("{collection.countlabel}", false), "12 games");
    assert_eq!(b.resolve("{list.index}/{list.count}", false), "3/12");
    assert_eq!(b.resolve("{game.size}", false), "12.0 GB");
    assert_eq!(b.resolve("{game.playtimelabel}", false), "3h 0m played");
    assert!(b.resolve("{game.lastplayedlabel}", false).starts_with("Last played "));
    assert_eq!(b.resolve("{unknown.key}x", false), "x");
    assert_eq!(b.resolve("plain", false), "plain");
    assert_eq!(b.resolve("broken {game.name", false), "broken {game.name");
    let empty = Binder::default();
    assert_eq!(empty.resolve("{game.name}", false), "");
}

#[test]
fn a_condition_with_accented_letters_or_symbols_is_read() {
    let g = Game::blank("Pokémon Snap");
    let b = Binder { game: Some(&g), ..Default::default() };
    assert!(b.condition("Pokémon Snap == {game.name}"));
    assert!(!b.condition("Pokémon Stadium == {game.name}"));
    assert!(b.condition("{game.name} != Pokémon Stadium && ★"));
    assert!(b.condition("é"), "plain text is true");
}

#[test]
fn the_platform_reads_as_a_name_but_names_files_as_stored() {
    let mut g = game();
    g.platform = Some("windows".into());
    let b = Binder { game: Some(&g), ..Default::default() };
    assert_eq!(b.resolve("{game.platform}", false), "Windows");
    assert_eq!(b.resolve("{game.platform}", true), "windows");
    // Theme pictures are named after the stored value (`platform/windows.png`).
    let mut v = vec![];
    b.path_candidates("images/platform/{game.platform}.png", &mut v);
    assert_eq!(v, ["images/platform/windows.png"]);
    g.platform = Some("PS2".into());
    let b = Binder { game: Some(&g), ..Default::default() };
    assert_eq!(b.resolve("{game.platform}", false), "Sony PlayStation 2");
}

#[test]
fn achievement_bindings() {
    let mut g = game();
    g.id = 987_654;
    let b =
        |g: &Game, t: &str| Binder { game: Some(g), page: true, ..Default::default() }.resolve(t, false).into_owned();
    let all = "{game.achievements}|{game.achievementsunlocked}|{game.achievementstotal}|\
               {game.achievementspercent}|{game.achievementslabel}";
    // Not looked up yet: everything empty (`visible_if` hides the element).
    assert_eq!(b(&g, all), "||||");
    set_achievements(g.id, Some((12, 40)));
    assert_eq!(b(&g, all), "12 / 40|12|40|0.3|12 of 40 achievements");
    // Never more than all of them.
    set_achievements(g.id, Some((41, 40)));
    assert_eq!(b(&g, "{game.achievements} {game.achievementspercent}"), "40 / 40 1");
    // A game without any reads empty, as does one forgotten again.
    set_achievements(g.id, Some((0, 0)));
    assert_eq!(b(&g, all), "||||");
    set_achievements(g.id, None);
    assert_eq!(b(&g, "{game.achievementslabel}"), "");
}

#[test]
fn lists_show_the_library_count_and_a_page_its_own_answer() {
    let mut g = game();
    g.id = 987_655;
    let list =
        |g: &Game| Binder { game: Some(g), ..Default::default() }.resolve("{game.achievements}", false).into_owned();
    let page = |g: &Game| {
        Binder { game: Some(g), page: true, ..Default::default() }.resolve("{game.achievements}", false).into_owned()
    };
    set_library_achievements(Arc::new(HashMap::from([(g.id, (31, 54))])));
    assert_eq!(list(&g), "31 / 54");
    // The page falls back to the library's count until its own answer is there.
    assert_eq!(page(&g), "31 / 54");
    // A title-only match shows on the page, never in the list.
    set_achievements(g.id, Some((3, 10)));
    assert_eq!(page(&g), "3 / 10");
    assert_eq!(list(&g), "31 / 54");
    // Library counts switched off: the list shows nothing.
    set_library_achievements(Arc::new(HashMap::new()));
    assert_eq!(list(&g), "");
    set_achievements(g.id, None);
}

#[test]
fn controller_and_deck_bindings() {
    let mut g = game();
    let b = |g: &Game, t: &str| Binder { game: Some(g), ..Default::default() }.resolve(t, false).into_owned();
    // Unknown: every binding is empty (chips and `visible_if` drop out).
    assert_eq!(b(&g, "{game.controller}{game.controllerlabel}{game.deck}{game.decklabel}"), "");
    g.meta.controller = Some(ControllerSupport::Partial);
    g.meta.deck = Some(DeckRating::Verified);
    assert_eq!(b(&g, "{game.controller}"), "partial");
    assert_eq!(b(&g, "{game.controllerlabel}"), "Partial controller support");
    assert_eq!(b(&g, "{game.controllershort}"), "Partial support");
    assert_eq!(b(&g, "{game.deck}|{game.decklabel}|{game.deckshort}"), "verified|Deck Verified|Verified");
    // ProtonDB: empty when unknown or not a tier.
    assert_eq!(b(&g, "{game.protondb}{game.protondblabel}"), "");
    g.meta.protondb = Some("Gold".into());
    assert_eq!(b(&g, "{game.protondb}|{game.protondblabel}|{game.protondbshort}"), "gold|ProtonDB Gold|Gold");
    g.meta.protondb = Some("shiny".into());
    assert_eq!(b(&g, "{game.protondb}{game.protondbshort}"), "");
    g.meta.protondb = None;
    // The user's setting wins over Steam's.
    g.controller_override = Some(ControllerSupport::None);
    assert_eq!(b(&g, "{game.controller}"), "none");
    assert_eq!(b(&g, "{game.controllerlabel}"), "No controller support");
}

#[test]
fn completion_and_score_bindings() {
    let mut g = game();
    g.user_rating = None;
    let b = |g: &Game, t: &str| Binder { game: Some(g), ..Default::default() }.resolve(t, false).into_owned();
    // Unset: empty, so chips / `visible_if` drop out.
    assert_eq!(b(&g, "{game.completion}{game.completionkey}{game.score}{game.rating}"), "");
    g.edits.completion = Some(CompletionStatus::PlanToPlay);
    g.edits.user_score = Some(85);
    assert_eq!(b(&g, "{game.completion}"), "Plan to play");
    assert_eq!(b(&g, "{game.completionkey}"), "plan_to_play");
    assert_eq!(b(&g, "{game.score}"), "85");
    assert_eq!(b(&g, "{game.rating}"), "0.85");
    // A star rating still wins.
    g.user_rating = Some(4);
    assert_eq!(b(&g, "{game.rating}"), "0.8");
    // Keys match the serde names (stable across both).
    for c in CompletionStatus::ALL {
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(json.trim_matches('"'), completion_key(c));
    }
}

#[test]
fn score_and_battery_bindings() {
    let mut g = game();
    let b = |g: &Game, t: &str| Binder { game: Some(g), ..Default::default() }.resolve(t, false).into_owned();
    assert_eq!(b(&g, "{game.scorelabel}"), "");
    g.edits.user_score = Some(70);
    assert_eq!(b(&g, "{game.scorelabel}"), "Your score 70");
    g.meta.community_score = Some(81);
    assert_eq!(b(&g, "{game.scorelabel}|{game.communityscore}"), "Players 81|81");
    g.meta.critic_score = Some(90);
    assert_eq!(b(&g, "{game.scorelabel}"), "Critics 90");
    g.meta.genres = vec!["A".into(), " ".into(), "B".into(), "C".into(), "D".into()];
    assert_eq!(b(&g, "{game.genrelist}"), "A|B|C");
    assert_eq!(Binder::default().resolve("{list.countlabel}", false), "");
    let one = Binder { list: Some((0, 1)), ..Default::default() };
    assert_eq!(one.resolve("{list.countlabel}", false), "1 game");

    let dir = tempfile::tempdir().unwrap();
    let mk = |name: &str, files: &[(&str, &str)]| {
        let d = dir.path().join(name);
        std::fs::create_dir_all(&d).unwrap();
        for (f, v) in files {
            std::fs::write(d.join(f), v).unwrap();
        }
    };
    assert_eq!(read_battery(dir.path()), None);
    mk("AC", &[("type", "Mains\n")]);
    mk("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("capacity", "40")]);
    assert_eq!(read_battery(dir.path()), None);
    mk("BAT0", &[("type", "Battery\n"), ("capacity", "82\n"), ("status", "Discharging\n")]);
    assert_eq!(read_battery(dir.path()), Some((82, false)));
}

#[test]
fn dates() {
    let s = format_date(1_700_000_000, "%Y-%m-%d");
    assert!(s.starts_with("2023-11-1"), "{s}");
    assert_eq!(format_date(0, "100%%"), "100%");
    let day = |date, fmt| format_day(date, fmt);
    assert_eq!(day("2011-04-19", "%a %e %B %Y").as_deref(), Some("Tue 19 April 2011"));
    assert_eq!(day("2011-04-19", "relative").as_deref(), Some("19 Apr 2011"));
    // A year alone has no day or month to show.
    assert_eq!(day("2011", "%Y").as_deref(), Some("2011"));
    assert_eq!(day("2011", "(%y) 100%%").as_deref(), Some("(11) 100%"));
    for fmt in ["%d %b %Y", "relative", "%b"] {
        assert_eq!(day("2011", fmt).as_deref(), Some("2011"), "{fmt}");
    }
    for not_one in ["", "1700000000", "2011-13-01", "2011-02-30", "2011-04", "2011-04-19-1", "19-04-2011", "Never"] {
        assert_eq!(day(not_one, "%Y"), None, "{not_one}");
    }
    assert_eq!(format_size(500), "500 B");
}

#[test]
fn every_key_finds_its_field() {
    for key in KEYS {
        assert!(field(key).is_some(), "{key}");
    }
    let arg = |key| field(key).map(|(_, arg)| arg);
    assert_eq!(arg("collection.art.hero"), Some("hero"));
    assert_eq!(arg("game.consoleart.mark"), Some("mark"));
    assert_eq!(arg("game.name"), Some(""));
    for key in ["", "game", "game.", "game.nmae", "nothing.name", "collection.art", "Game.name", " game.name"] {
        assert!(field(key).is_none(), "{key:?}");
    }
    // Any name under `art.` is a stored path, one Lodestar doesn't know giving nothing.
    let g = Game { art: Art { cover: Some("/c.jpg".into()), ..Default::default() }, ..Game::blank("x") };
    assert_eq!(Binder::default().with_game(Some(&g)).resolve("{art}{art.}{art.nothing}{art.cover}", false), "/c.jpg");
}

#[test]
fn only_one_whole_stored_binding_is_a_stored_path() {
    let stored = |e: &str| crate::theme::render::expr::template(e).stored();
    for e in [
        "{art.cover}",
        " {art.hero} ",
        "video:{art.video}",
        "{collection.hero}",
        "{collection.art.card}",
        "{game.consoleart.mark}",
        "{art.foo}",
        "{art.}",
        "{collection.art.}",
    ] {
        assert!(stored(e), "{e}");
    }
    for e in [
        "x{art.cover}",
        "{art.cover}.png",
        "{collection.name}",
        "{game.name}",
        "{art.cover | x}",
        "{ art.cover }",
        "{art.my cover}",
        "{art}",
        "{collection.}",
        "{art.hero}{art.cover}",
        "bg.png",
        "/abs.png",
        "",
    ] {
        assert!(!stored(e), "{e}");
    }
}

#[test]
fn ui_values_follow_the_desktop_settings_and_are_empty_elsewhere() {
    let ui = super::super::DeskUi { show_names: true, background_image: true, cover_width: 180.0, cover_height: 270.0 };
    let b = Binder { desk: Some(DeskValues { ui, ..Default::default() }), ..Default::default() };
    let all = "{ui.show_names}|{ui.background_image}|{ui.cover_width}|{ui.cover_height}";
    assert_eq!(b.resolve(all, false), "true|true|180|270");
    let ui = super::super::DeskUi { cover_width: 170.5, ..Default::default() };
    let b = Binder { desk: Some(DeskValues { ui, ..Default::default() }), ..Default::default() };
    assert_eq!(b.resolve(all, false), "||170.5|0");
    assert_eq!(Binder::default().resolve(all, false), "|||", "nothing outside the desktop's parts");
}

#[test]
fn the_background_rule_is_the_ambient_one_for_every_choice_and_theme() {
    use crate::config::DesktopView;
    use crate::theme::DesktopStyle;
    use crate::ui::desktop::DesktopUi;
    let dir = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(dir.path());
    for choice in [None, Some(true), Some(false)] {
        for (theme, details_only) in [(false, false), (true, false), (true, true)] {
            for view in [DesktopView::Grid, DesktopView::Details] {
                let style = DesktopStyle {
                    background_image: theme,
                    background_image_details_only: details_only,
                    ..Default::default()
                };
                let mut t = (*st.desktop_theme).clone();
                t.file.desktop = style.clone();
                st.desktop_theme = Arc::new(t);
                st.config.desktop.background_image = choice;
                st.config.desktop.view = view;
                let rule = super::super::DeskUi::background_image(choice, &style, view == DesktopView::Details);
                assert_eq!(rule, DesktopUi::ambient_enabled(&st), "{choice:?} {theme} {details_only} {view:?}");
                assert_eq!(rule, choice.unwrap_or(theme && (!details_only || view == DesktopView::Details)));
            }
        }
    }
}

#[test]
fn item_values_say_where_a_tile_is_in_its_list() {
    use super::super::ItemPlace;
    let all = "{item.hovered}|{item.selected}|{item.index}|{item.first}|{item.last}|{item.alt}";
    let at = |place: ItemPlace| {
        Binder { desk: Some(DeskValues { place, ..Default::default() }), ..Default::default() }.resolve(all, false)
    };
    assert_eq!(at(ItemPlace { hovered: true, selected: false, index: 0, count: 3 }), "true||0|true||");
    assert_eq!(at(ItemPlace { hovered: false, selected: true, index: 1, count: 3 }), "|true|1|||true");
    assert_eq!(at(ItemPlace { index: 2, count: 3, ..Default::default() }), "||2||true|");
    assert_eq!(at(ItemPlace { index: 0, count: 1, ..Default::default() }), "||0|true|true|");
    assert_eq!(at(ItemPlace::default()), "|||||", "a part drawn once has no item");
    assert_eq!(Binder::default().resolve(all, false), "|||||");
}
