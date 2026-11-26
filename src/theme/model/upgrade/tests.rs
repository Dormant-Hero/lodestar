use super::*;
use crate::theme::model::{Element, ThemeFile};

fn upgraded(src: &str) -> Table {
    let mut t: Table = toml::from_str(src).unwrap();
    upgrade(&mut t);
    t
}

fn ids(t: &Table, view: &str) -> Vec<String> {
    let mut out = vec![];
    fn walk(els: &[Value], out: &mut Vec<String>) {
        for e in els.iter().filter_map(Value::as_table) {
            out.push(e.get("id").and_then(Value::as_str).unwrap_or("-").to_string());
            if let Some(Value::Array(c)) = e.get("children") {
                walk(c, out);
            }
        }
    }
    walk(t[view]["elements"].as_array().unwrap(), &mut out);
    out
}

const NAMED: &str = r##"
[[games.elements]]
type = "image"
name = "Background"
[[games.elements]]
type = "text"
name = "Title"
[[games.elements]]
type = "stack"
name = "Facts"
[[games.elements.children]]
type = "text"
name = "Title"
[[games.elements]]
type = "text"
[[games.elements]]
type = "text"
name = "Title"
[[games.elements]]
type = "grid"
name = "List"
[[games.elements.item_elements]]
type = "text"
name = "Title"

[overrides.steam.games.Title]
style = { font_size = 0.08 }
[overrides.steam.games.Ghost]
opacity = 0.5
[variants.Big.games.List]
columns = 3
"##;

#[test]
fn named_elements_get_ids_free_in_their_scope() {
    let t = upgraded(NAMED);
    // The stack's child shares the view's scope; an unnamed element gets none.
    assert_eq!(ids(&t, "games"), ["background", "title", "facts", "title-2", "-", "title-3", "list"]);
    let item = &t["games"]["elements"][5]["item_elements"][0];
    assert_eq!(item["id"].as_str(), Some("title"), "an item template is a scope of its own");
}

#[test]
fn a_patch_by_name_reaches_the_same_elements_by_id() {
    let t = upgraded(NAMED);
    let steam = t["overrides"]["steam"]["games"].as_table().unwrap();
    // Master patched every top-level element called "Title": now one entry per id.
    let mut keys: Vec<&str> = steam.keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["Ghost", "title", "title-3"]);
    assert_eq!(steam["title"], steam["title-3"]);
    assert!(t["variants"]["Big"]["games"].as_table().unwrap().contains_key("list"));
}

#[test]
fn a_repeated_id_is_replaced_after_the_first() {
    let src = r##"
[[games.elements]]
type = "rect"
id = "bar"
name = "Bar"
[[games.elements]]
type = "rect"
id = "bar"
name = "Bar left"
"##;
    assert_eq!(ids(&upgraded(src), "games"), ["bar", "bar-left"]);
}

#[test]
fn upgrading_twice_changes_nothing_more() {
    let once = upgraded(NAMED);
    let mut twice = once.clone();
    upgrade(&mut twice);
    assert_eq!(once, twice);
}

#[test]
fn ids_stay_the_same_for_an_unchanged_file() {
    let a = ThemeFile::parse(NAMED).unwrap();
    let b = ThemeFile::parse(NAMED).unwrap();
    let ids = |f: &ThemeFile| f.games.elements.iter().map(|e| e.common().id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&a), ids(&b));
    // And the creator's save writes them, so they stay put from then on.
    let saved = ThemeFile::parse(&a.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(ids(&saved), ids(&a));
    assert!(matches!(&saved.games.elements[1], Element::Text { common, .. } if common.id == "title"));
}
