use super::*;
use crate::theme::model::ThemeFile;

fn taken(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

#[test]
fn an_id_is_the_slug_of_the_name_made_free_in_its_scope() {
    assert_eq!(element_id("Cover Art", "image", &taken(&[])), "cover-art");
    assert_eq!(element_id("Cover Art", "image", &taken(&["cover-art"])), "cover-art-2");
    assert_eq!(element_id("Cover Art", "image", &taken(&["cover-art", "cover-art-2"])), "cover-art-3");
    assert_eq!(element_id("  __Title__ ", "text", &taken(&[])), "__title__");
    assert_eq!(element_id("幻想乡", "text", &taken(&[])), "text");
    assert_eq!(element_id("幻想乡", "text", &taken(&["text"])), "text-2");
    assert_eq!(element_id("", "box", &taken(&[])), "box");
}

#[test]
fn a_long_name_is_cut_so_the_suffix_still_fits() {
    let name = "word ".repeat(30);
    let id = element_id(&name, "text", &taken(&[]));
    assert!(id.len() <= 56 && !id.ends_with('-'), "{id}");
    let second = element_id(&name, "text", &taken(&[&id]));
    assert!(is_element_id(&second), "{second}");
    let unbroken = "x".repeat(100);
    assert_eq!(element_id(&unbroken, "text", &taken(&[])).len(), 56);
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
