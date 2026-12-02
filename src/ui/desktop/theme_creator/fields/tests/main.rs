//! Which rows an element shows before "All settings" is opened.

use super::*;

const TOP: Place = Place { parent: Parent::Screen, desktop: false, base: true };

/// The rows of the `name`d element of Lodestar's own theme's games screen shown by default,
/// and the keys it sets (as saving writes them).
fn shown(name: &str) -> (Vec<&'static str>, Vec<String>) {
    let (file, _) = ThemeFile::load(include_str!("../../../../../../assets/themes/lodestar.toml")).expect("loads");
    let at = file.games.elements.iter().position(|e| e.common().name == name).expect("the element");
    let e = &file.games.elements[at];
    // As saving writes it: the keys it sets.
    let saved: toml::Table = toml::from_str(&file.to_theme_toml(None).expect("writes")).expect("reads");
    let set = saved["games"]["elements"][at].as_table().expect("the element").clone();
    let keys: Vec<String> = set.keys().filter(|k| *k != "type").cloned().collect();
    let kind = kinds::kind(e.kind()).expect("a kind");
    let rows = kind.rows();
    let defaults = e.to_table().expect("a table");
    let shown = rows
        .iter()
        .filter(|r| kind.shows_by_default(r, set.contains_key(r.path), &r.verdict(TOP, &rows, &set, &defaults)))
        .map(|r| r.path)
        .collect();
    (shown, keys)
}

#[test]
fn the_shelf_shows_what_it_sets_its_unset_main_keys_and_when_it_shows() {
    let (shown, set) = shown("shelf");
    // The file names 21 keys and the id; three of them hold their defaults, which saving
    // leaves out, so they show as main keys that aren't set.
    assert_eq!(set.len(), 19, "18 keys and the id: {set:?}");
    let mut want: Vec<&str> = set.iter().map(String::as_str).filter(|k| *k != "id").collect();
    want.extend(["orientation", "item_align", "item_text", "item_caption", "visible", "visible_if", "hidden_if"]);
    let mut got = shown.clone();
    got.sort();
    want.sort();
    assert_eq!(got, want);
    assert_eq!(shown.len(), 25);
}

#[test]
fn a_text_shows_its_main_keys_and_what_it_sets() {
    let (shown, set) = shown("title");
    println!("text “title”: sets {} keys, shows {} rows: {shown:?}", set.len(), shown.len());
    for key in set.iter().filter(|k| *k != "id") {
        assert!(shown.contains(&key.as_str()), "{key} is set");
    }
    for key in ["name", "text", "style", "pos", "size", "z", "origin", "visible", "visible_if", "hidden_if"] {
        assert!(shown.contains(&key), "{key} is a main key");
    }
    let wraps = set.iter().any(|k| k == "overflow");
    assert_eq!(shown.contains(&"max_lines"), wraps || set.iter().any(|k| k == "max_lines"));
    assert!(!shown.contains(&"id") && (!shown.contains(&"opacity") || set.iter().any(|k| k == "opacity")));
}

#[test]
fn a_kind_no_theme_uses_yet_shows_every_key_of_its_own() {
    for key in ["badges", "box", "slot"] {
        let kind = kinds::kind(key).expect("a kind");
        let own: Vec<&str> = kind.own.iter().map(|r| r.path).collect();
        assert!(kind.rows().iter().filter(|r| own.contains(&r.path)).all(|r| kind.is_main(r)), "{key}");
    }
    let boxed = kinds::kind("box").expect("a kind");
    assert!(boxed.rows().iter().filter(|r| r.path == "layout").all(|r| boxed.is_main(r)));
    assert!(boxed.rows().iter().filter(|r| r.path == "name").all(|r| !boxed.is_main(r)));
}
