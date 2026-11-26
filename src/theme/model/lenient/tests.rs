use super::*;
use crate::theme::model::ThemeFile;

/// A theme in the writer's own layout (so writing it back gives the same text), with one element of a kind this Lodestar doesn't
/// know and one stack whose `gap` holds a word.
const VIEW: &str = r##"[theme]
aspect = 1.7777778
author = ""
controller = true
description = ""
format = 2
name = "Lenient"
origin = "lodestar"
version = "1"

[palette]
accent = "#4f8cff"
accent_text = "#ffffff"
background = "#0f1218"
border = "#2a3240"
danger = "#ff5d5d"
dark = true
favorite = "#ffc857"
selection = "#7fb0ff"
surface = "#161b24"
surface_alt = "#1f2632"
text = "#e8ecf2"
text_dim = "#8a94a6"

[fonts]

[collections]
elements = []

[games]

[[games.elements]]
type = "image"
id = "bg"
size = [1.0, 1.0]
path = "{art.hero}"

[[games.elements]]
type = "sparkles"
id = "fx"
pos = [0.1, 0.2]
density = 3

[[games.elements]]
type = "stack"
id = "row1"
pos = [0.1, 0.8]
size = [0.8, 0.1]
gap = "wide"

[[games.elements.children]]
type = "text"
id = "title"
text = "{game.name}"
"##;

#[test]
fn an_unknown_kind_and_a_wrongly_typed_key_cost_only_themselves() {
    let t = ThemeFile::parse(VIEW).unwrap();
    let els = &t.games.elements;
    assert_eq!(els.len(), 3);
    match &els[1] {
        Element::Unknown { common, raw, reason } => {
            assert!(reason.contains("sparkles"), "{reason}");
            assert_eq!(common.pos, [0.1, 0.2]);
            assert_eq!(raw["density"].as_integer(), Some(3));
        }
        e => panic!("{e:?}"),
    }
    match &els[2] {
        Element::Stack { gap, children, common, .. } => {
            assert_eq!(*gap, 0.0, "the key that failed keeps its default");
            assert_eq!(children.len(), 1);
            assert_eq!(common.pos, [0.1, 0.8]);
            assert!(common.unread.contains("gap"));
        }
        e => panic!("{e:?}"),
    }
}

#[test]
fn both_are_written_back_byte_equal() {
    let t = ThemeFile::parse(VIEW).unwrap();
    assert_eq!(t.to_theme_toml(None).unwrap(), VIEW);
}

#[test]
fn a_moved_element_takes_its_unread_value_along() {
    let mut t = ThemeFile::parse(VIEW).unwrap();
    let stack = t.games.elements.remove(2);
    t.games.elements.insert(0, stack);
    // Another stack now sits where the first one was; it must not get the word.
    let other = Element::from_table(toml::from_str("type = \"stack\"\nid = \"row2\"").unwrap());
    t.games.elements.insert(2, other);
    let text = t.to_theme_toml(None).unwrap();
    let back: Table = toml::from_str(&text).unwrap();
    let els = back["games"]["elements"].as_array().unwrap();
    assert_eq!(els[0]["gap"].as_str(), Some("wide"));
    assert!(els[2].get("gap").is_none(), "{text}");
}

#[test]
fn an_edit_of_the_key_replaces_the_raw_value() {
    let mut t = ThemeFile::parse(VIEW).unwrap();
    if let Element::Stack { gap, .. } = &mut t.games.elements[2] {
        *gap = 0.02;
    }
    t.games.elements[2].drop_edited_unread();
    let text = t.to_theme_toml(None).unwrap();
    assert!(text.contains("gap = 0.02"), "{text}");
    assert!(!text.contains("wide"), "{text}");
}

#[test]
fn an_element_without_a_type_or_with_a_number_for_one_is_unknown() {
    for src in ["id = \"x\"", "type = 3"] {
        let e = Element::from_table(toml::from_str(src).unwrap());
        assert!(matches!(e, Element::Unknown { .. }), "{src}");
        assert_eq!(e.to_table().unwrap(), toml::from_str::<Table>(src).unwrap());
    }
}

#[test]
fn a_broken_child_never_fails_its_parent() {
    let src = r##"
[[games.elements]]
type = "stack"
[[games.elements.children]]
type = "hologram"
[[games.elements.children]]
type = "text"
max_lines = "two"
"##;
    let t = ThemeFile::parse(src).unwrap();
    let Element::Stack { children, .. } = &t.games.elements[0] else { panic!() };
    assert!(matches!(children[0], Element::Unknown { .. }));
    assert!(children[1].common().unread.contains("max_lines"));
}

#[test]
fn sections_and_named_entries_keep_what_they_cant_read() {
    let src = r##"
[theme]
name = "S"
aspect = "wide"

[palette]
accent = "not a colour"
text = "#ffffff"

[sounds]
scroll = "tick.wav"
back = 7

[collection_art.ps2]
card = 5
hero = "ps2.png"

[collection_art]
snes = "snes.png"
"##;
    let t = ThemeFile::parse(src).unwrap();
    assert_eq!(t.theme.name, "S");
    assert!(t.theme.unread.contains("aspect"));
    assert!(t.palette.unread.contains("accent"));
    assert_eq!(t.palette.text, crate::theme::model::Color::WHITE);
    assert_eq!(t.sounds.get("scroll").map(String::as_str), Some("tick.wav"));
    assert!(t.unread.contains("sounds.back"));
    assert_eq!(t.collection_art["ps2"].hero.as_deref(), Some("ps2.png"));
    assert!(t.collection_art["ps2"].unread.contains("card"));
    assert!(t.unread.contains("collection_art.snes"));
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back["theme"]["aspect"].as_str(), Some("wide"));
    assert_eq!(back["palette"]["accent"].as_str(), Some("not a colour"));
    assert_eq!(back["sounds"]["back"].as_integer(), Some(7));
    assert_eq!(back["collection_art"]["ps2"]["card"].as_integer(), Some(5));
    assert_eq!(back["collection_art"]["snes"].as_str(), Some("snes.png"));
    assert_eq!(ThemeFile::parse(&t.to_theme_toml(None).unwrap()).unwrap(), t);
}

#[test]
fn a_style_table_keeps_its_own_unread_keys() {
    let src = "type = \"text\"\ntext = \"x\"\nstyle = { font_size = \"big\", align = \"center\" }";
    let e = Element::from_table(toml::from_str(src).unwrap());
    let Element::Text { style, common, .. } = &e else { panic!("{e:?}") };
    assert!(common.unread.is_empty());
    assert!(style.unread.contains("font_size"));
    assert_eq!(style.align, crate::theme::model::Align::Center);
    let t = e.to_table().unwrap();
    assert_eq!(t["style"]["font_size"].as_str(), Some("big"));
}

#[test]
fn numbers_keep_their_short_form_through_the_lenient_writers() {
    let src = "[[games.elements]]\ntype = \"image\"\nblur = 0.022\nopacity = 0.6\nstyle_note = 1\n";
    let t = ThemeFile::parse(src).unwrap();
    let text = toml::to_string(&t).unwrap();
    assert!(text.contains("blur = 0.022") && text.contains("opacity = 0.6"), "{text}");
}
