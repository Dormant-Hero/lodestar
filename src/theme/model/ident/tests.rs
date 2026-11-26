use super::*;
use crate::test_support::within;
use crate::theme::model::ThemeFile;

fn taken(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

/// One id from a scope that holds `ids`.
fn id(name: &str, kind: &str, ids: &[&str]) -> String {
    IdScope::new(taken(ids)).claim(name, kind)
}

#[test]
fn an_id_is_the_slug_of_the_name_made_free_in_its_scope() {
    assert_eq!(id("Cover Art", "image", &[]), "cover-art");
    assert_eq!(id("Cover Art", "image", &["cover-art"]), "cover-art-2");
    assert_eq!(id("Cover Art", "image", &["cover-art", "cover-art-2"]), "cover-art-3");
    assert_eq!(id("  __Title__ ", "text", &[]), "__title__");
    assert_eq!(id("幻想乡", "text", &[]), "text");
    assert_eq!(id("幻想乡", "text", &["text"]), "text-2");
    assert_eq!(id("", "box", &[]), "box");
}

#[test]
fn a_long_name_is_cut_so_the_suffix_still_fits() {
    let name = "word ".repeat(30);
    let first = id(&name, "text", &[]);
    assert!(first.len() <= 56 && !first.ends_with('-'), "{first}");
    let second = id(&name, "text", &[&first]);
    assert!(is_element_id(&second), "{second}");
    let unbroken = "x".repeat(100);
    assert_eq!(id(&unbroken, "text", &[]).len(), 56);
}

#[test]
fn one_name_on_fifty_thousand_elements_does_not_restart_the_search() {
    // A search that starts at `-2` on every claim costs k²/2 probes: 50,000 same-named
    // elements took about 76 s, so the deadline fires long before a fast machine could
    // pass this by accident. The ids themselves are the second half of the test: a search
    // that guesses (doubling, then bisecting) is quick but hands out other ids.
    let ids = within(5, || {
        let mut scope = IdScope::new(HashSet::new());
        (0..50_000).map(|_| scope.claim("Title", "text")).collect::<Vec<_>>()
    });
    assert_eq!(ids[0], "title");
    assert_eq!(ids[1], "title-2");
    assert_eq!(ids[49_999], "title-50000");
}

#[test]
fn a_free_suffix_the_search_passed_is_still_taken_afterwards() {
    // The memo may not skip a suffix the file itself holds: `title-2` is taken, so the
    // names after the first get `title-3`, `title-4` … and `title-9`, taken as well, is
    // stepped over rather than handed out twice.
    let mut scope = IdScope::new(taken(&["title", "title-2", "title-9"]));
    let ids: Vec<String> = (0..8).map(|_| scope.claim("Title", "text")).collect();
    assert_eq!(ids, ["title-3", "title-4", "title-5", "title-6", "title-7", "title-8", "title-10", "title-11"]);
}

#[test]
fn ids_use_a_small_charset() {
    assert!(is_element_id("hero_2-b"));
    for bad in ["", "a/b", "a b", "é", &"x".repeat(65)] {
        assert!(!is_element_id(bad), "{bad}");
    }
}

#[test]
fn duplicates_are_found_per_scope() {
    let src = r##"
[[games.elements]]
type = "text"
id = "title"
[[games.elements]]
type = "stack"
id = "row"
[[games.elements.children]]
type = "text"
id = "title"
[[games.elements]]
type = "grid"
id = "grid"
[[games.elements.item_elements]]
type = "text"
id = "title"
[[games.elements.item_elements]]
type = "text"
id = "badge"
[[games.elements.item_elements]]
type = "text"
id = "badge"
"##;
    // Read without the upgrade, which would give the repeated ones new ids.
    let t: ThemeFile = toml::from_str(src).unwrap();
    // `title` in the item template is another scope; inside the stack it is the view's.
    assert_eq!(duplicate_ids(&t.games.elements), vec!["title".to_string(), "badge".to_string()]);
    assert_eq!(scope_ids(&t.games.elements), taken(&["title", "row", "grid"]));
}

#[test]
fn norm_keeps_letters_and_digits() {
    assert_eq!(norm("AllyNite_e1f711b2-77"), "allynite-e1f711b2-77");
    assert_eq!(norm("Aniki_Lite"), "aniki-lite");
    assert_eq!(norm("  Top Bar  "), "top-bar");
    assert_eq!(norm("幻想乡"), "");
}

#[test]
fn creator_ids_fit_whatever_the_names() {
    assert_eq!(creator_id("Marko", "Night Shelf", "k3v9qa"), "marko.night-shelf.k3v9qa");
    assert_eq!(creator_id("", "Night Shelf", "k3v9qa"), "local.night-shelf.k3v9qa");
    assert_eq!(creator_id("Marko", "幻想乡·太阳花田", "k3v9qa"), "marko.theme.k3v9qa");
    assert_eq!(creator_id("幻想乡", "", "k3v9qa"), "local.theme.k3v9qa");
    let long = "word ".repeat(20);
    let id = creator_id(&long, &long, "k3v9qa");
    assert!(id.len() <= 88 && is_claim(&id), "{id}");
    let tag = random_tag();
    assert!(tag.len() == 6 && tag.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()), "{tag}");
}

#[test]
fn claims_are_well_formed_and_outside_lodestars_namespaces() {
    for ok in ["marko.night-shelf.k3v9qa", "marko-night-shelf", "a_b"] {
        assert!(is_claim(ok), "{ok}");
    }
    for bad in ["", ".a", "a.", "a..b", "A.b", "a b", "lodestar.shelf", "playnite.aniki-lite", "dir.shelf"] {
        assert!(!is_claim(bad), "{bad}");
    }
    assert!(is_theme_id("lodestar.shelf"));
    assert!(!is_claim(&"x".repeat(97)));
    assert_eq!(builtin_identity("Lodestar Ambient"), "lodestar.lodestar-ambient");
    assert_eq!(playnite_identity("AllyNite_e1f711b2"), "playnite.allynite-e1f711b2");
}

#[test]
fn box_children_share_their_screens_scope_and_a_repeated_box_has_its_own() {
    let src = r##"
[[desktop.views.page.elements]]
type = "text"
id = "title"
[[desktop.views.page.elements]]
type = "box"
id = "facts"
[[desktop.views.page.elements.children]]
type = "text"
id = "title"
[[desktop.views.page.elements]]
type = "box"
id = "genres"
repeat = "{game.genres}"
[[desktop.views.page.elements.children]]
type = "text"
id = "chip"
[[desktop.views.page.elements.children]]
type = "text"
id = "chip"
"##;
    let t = ThemeFile::parse(src).unwrap();
    let els = &t.desktop.views.get(crate::theme::model::DeskPart::Page).unwrap().elements;
    assert_eq!(duplicate_ids(els), vec!["title".to_string(), "chip".to_string()]);
    assert_eq!(scope_ids(els), taken(&["title", "facts", "genres"]));
}
