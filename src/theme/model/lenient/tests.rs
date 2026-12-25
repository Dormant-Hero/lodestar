use super::*;
use crate::theme::model::{FORMAT, ThemeFile};

/// A theme in the writer's own layout (so writing it back gives the same text), with one element of a kind this Lodestar doesn't
/// know and one stack whose `gap` holds a word.
fn view() -> String {
    format!("{VIEW_HEAD}format = {FORMAT}\n{VIEW_REST}")
}

const VIEW_HEAD: &str = r##"[theme]
aspect = 1.7777778
author = ""
controller_mode = true
description = ""
"##;

const VIEW_REST: &str = r##"name = "Lenient"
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
    let t = ThemeFile::parse(&view()).unwrap();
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
            assert_eq!(gap.get(), 0.0, "the key that failed keeps its default");
            assert_eq!(children.len(), 1);
            assert_eq!(common.pos, [0.1, 0.8]);
            assert!(common.unread.contains("gap"));
        }
        e => panic!("{e:?}"),
    }
}

#[test]
fn both_are_written_back_byte_equal() {
    let t = ThemeFile::parse(&view()).unwrap();
    assert_eq!(t.to_theme_toml(None).unwrap(), view());
}

#[test]
fn a_moved_element_takes_its_unread_value_along() {
    let mut t = ThemeFile::parse(&view()).unwrap();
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
    let mut t = ThemeFile::parse(&view()).unwrap();
    if let Element::Stack { gap, .. } = &mut t.games.elements[2] {
        gap.set(0.02);
    }
    t.games.elements[2].drop_edited_unread();
    let text = t.to_theme_toml(None).unwrap();
    assert!(text.contains("gap = 0.02"), "{text}");
    assert!(!text.contains("wide"), "{text}");
}

#[test]
fn an_edit_replaces_a_kept_section_and_a_kept_named_entry() {
    let src = "palette = 5\nfonts = 9\n[overrides]\nsteam = 7\n";
    let mut t = ThemeFile::parse(src).unwrap();
    assert!(t.unread.contains("palette") && t.unread.contains("fonts") && t.unread.contains("overrides.steam"));
    t.palette.accent = crate::theme::model::Color::parse("#ff0000").unwrap();
    t.overrides.insert(
        "steam".into(),
        crate::theme::model::CollectionOverride { display_name: Some("Steam".into()), ..Default::default() },
    );
    t.drop_edited_unread();
    assert!(!t.unread.contains("palette"), "the edited section's raw value is forgotten");
    assert!(!t.unread.contains("overrides.steam"), "the entry the map has again is forgotten");
    assert!(t.unread.contains("fonts"), "a section nobody touched keeps what couldn't be read");
    let text = t.to_theme_toml(None).unwrap();
    assert!(text.contains("accent = \"#ff0000\"") && !text.contains("palette = 5"), "{text}");
    assert!(text.contains("display_name = \"Steam\"") && !text.contains("steam = 7"), "{text}");
    assert!(text.contains("fonts = 9"), "{text}");
    assert_eq!(ThemeFile::parse(&text).unwrap(), t, "the file says what the model holds");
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
fn a_named_entrys_newer_keys_follow_it_when_it_is_renamed() {
    let src = r##"
[overrides.steam]
display_name = "Steam"
mood = "calm"

[collection_art.ps2]
hero = "ps2.png"
glow = "soon"

[color_schemes.light]
label = "Light"
sparkle = true
"##;
    let raw: Table = toml::from_str(src).unwrap();
    let mut t = ThemeFile::parse(src).unwrap();
    assert_eq!(t.overrides["steam"].extra["mood"].as_str(), Some("calm"), "the key is in the entry");
    let steam = t.overrides.remove("steam").unwrap();
    t.overrides.insert("valve".into(), steam);
    let ps2 = t.collection_art.remove("ps2").unwrap();
    t.collection_art.insert("playstation2".into(), ps2);
    let light = t.color_schemes.remove("light").unwrap();
    t.color_schemes.insert("day".into(), light);
    let back: Table = toml::from_str(&t.to_theme_toml(Some(&raw)).unwrap()).unwrap();
    assert_eq!(back["overrides"]["valve"]["mood"].as_str(), Some("calm"));
    assert!(back["overrides"].get("steam").is_none(), "{back:?}");
    assert_eq!(back["collection_art"]["playstation2"]["glow"].as_str(), Some("soon"));
    assert_eq!(back["color_schemes"]["day"]["sparkle"].as_bool(), Some(true));

    // A new entry under a dead one's name is its own: it doesn't inherit the keys.
    let mut t = ThemeFile::parse(src).unwrap();
    t.collection_art.insert(
        "ps2".into(),
        crate::theme::model::CollectionArt { card: Some("card.png".into()), ..Default::default() },
    );
    let back: Table = toml::from_str(&t.to_theme_toml(Some(&raw)).unwrap()).unwrap();
    assert!(back["collection_art"]["ps2"].get("glow").is_none(), "{back:?}");
}

#[test]
fn an_untouched_unknown_part_is_written_back_unchanged() {
    let src = "type = \"sparkles\"\nid = \"fx\"\nvisible = true\ndensity = 3\nmood = \"calm\"\n";
    let raw: Table = toml::from_str(src).unwrap();
    let e = Element::from_table(raw.clone());
    assert_eq!(e.to_table().unwrap(), raw, "nothing is added, nothing is dropped");
    // What the part holds and this Lodestar couldn't read as an id or a flag stays as it is.
    let odd: Table = toml::from_str("type = \"sparkles\"\nid = 5\nvisible = \"sometimes\"\n").unwrap();
    assert_eq!(Element::from_table(odd.clone()).to_table().unwrap(), odd);
}

#[test]
fn an_unknown_part_hidden_in_the_creator_stays_hidden() {
    // The layer panel's eye works on a part Lodestar can't read too.
    let mut e = Element::from_table(toml::from_str("type = \"sparkles\"\nid = \"fx\"\n").unwrap());
    e.common_mut().visible = false;
    let t = e.to_table().unwrap();
    assert_eq!(t["visible"].as_bool(), Some(false));
    assert!(!Element::from_table(t).common().visible);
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
fn a_key_a_style_doesnt_know_is_kept_and_named() {
    let src = "[[games.elements]]\ntype = \"text\"\nid = \"t\"\ntext = \"x\"\n\
               style = { colour = \"#ff0000\", font_size = 0.05 }\n";
    let (mut t, notes) = ThemeFile::load(src).unwrap();
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(keys, ["[games] t.style.colour"]);
    let Element::Text { style, .. } = &t.games.elements[0] else { panic!() };
    assert_eq!(style.font_size.get(), 0.05, "the rest of the style is read");
    t.games.elements[0].common_mut().pos[0] = 0.3;
    t.games.elements[0].drop_edited_unread();
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back["games"]["elements"][0]["style"]["colour"].as_str(), Some("#ff0000"));
}

/// The value at `steps` of `v`, through tables and lists.
fn at_mut<'a>(v: &'a mut Value, steps: &[&str]) -> Option<&'a mut Value> {
    steps.iter().try_fold(v, |v, step| match v {
        Value::Table(t) => t.get_mut(*step),
        Value::Array(a) => a.get_mut(step.parse::<usize>().ok()?),
        _ => None,
    })
}

/// Put `v` at `steps` of `root`, or take that key out.
fn put_at(root: &mut Value, steps: &[&str], v: Option<Value>) {
    let (last, on_the_way) = steps.split_last().expect("a key");
    let Some(Value::Table(t)) = at_mut(root, on_the_way) else { panic!("no table at {steps:?}") };
    match v {
        Some(v) => t.insert(last.to_string(), v),
        None => t.remove(*last),
    };
}

/// The element table `src` as the element read from it writes it, and as it should: what the
/// element read without its values that couldn't be read writes, with those put back at their
/// places. So a table read key by key adds nothing beside its own defaults.
fn written_and_wanted(src: &Table) -> (Value, Value) {
    let e = Element::from_table(src.clone());
    let unread: Vec<(String, Value)> = e.unread_values().map(|(k, u)| (k.to_string(), u.raw.clone())).collect();
    let mut clean = Value::Table(src.clone());
    for (k, _) in &unread {
        put_at(&mut clean, &k.split('.').collect::<Vec<_>>(), None);
    }
    let Value::Table(clean) = clean else { unreachable!() };
    let clean = Element::from_table(clean);
    assert_eq!(clean.unread_values().count(), 0, "{clean:?}");
    let mut want = Value::Table(clean.to_table().unwrap());
    for (k, raw) in unread {
        put_at(&mut want, &k.split('.').collect::<Vec<_>>(), Some(raw));
    }
    (Value::Table(e.to_table().unwrap()), want)
}

/// The note names the key itself where its table is read key by key (a text style, `tiles`),
/// and the whole table where it is read as one value.
#[test]
fn a_key_the_tables_inside_an_element_dont_know_is_kept_and_named() {
    for (kind, line, key, note) in [
        ("grid", "tiles = { image_scale = 0.9, zzkey = 1 }", "tiles", "tiles.zzkey"),
        ("grid", "selected_glow = { color = \"#ffffff\", zzkey = 1 }", "selected_glow", "selected_glow.zzkey"),
        ("rect", "transitions = { zzkey = 1 }", "transitions", "transitions.zzkey"),
        ("rect", "transitions = { appear = { opacity = 0.0, zzkey = 1 } }", "transitions", "transitions.appear.zzkey"),
        ("rect", "color = { stops = [[\"#000000\", 0.0], [\"#ffffff\", 1.0]], zzkey = 1 }", "color", "color.zzkey"),
        ("rail", "entries = [{ key = \"home\", zzkey = 1 }]", "entries", "entries.0.zzkey"),
        ("image", "tint = { stop = [[\"#ffffff\", 0.0]] }", "tint", "tint"),
        ("grid", "tiles = 5", "tiles", "tiles"),
        ("grid", "tiles = { selector_color = 5 }", "tiles", "tiles.selector_color"),
        ("rect", "transitions = { focus = 5 }", "transitions", "transitions.focus"),
    ] {
        let src = format!("[[games.elements]]\ntype = \"{kind}\"\nid = \"e\"\n{line}\n");
        let (mut t, notes) = ThemeFile::load(&src).unwrap();
        let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, [format!("[games] e.{note}")], "{line}");
        t.games.elements[0].common_mut().pos[0] = 0.3;
        t.games.elements[0].drop_edited_unread();
        let text = t.to_theme_toml(None).unwrap();
        let back: Table = toml::from_str(&text).unwrap();
        let (written, want) = written_and_wanted(&toml::from_str(&format!("type = \"{kind}\"\n{line}")).unwrap());
        assert_eq!(back["games"]["elements"][0][key], want[key], "{text}");
        assert_eq!(written[key], want[key]);
    }
}

/// `tiles` and `transitions` are read apart from the rest of an element; on an element without
/// tiles, and on one of a kind Lodestar doesn't know, they stay what they were.
#[test]
fn keys_read_apart_from_an_element_stay_put_where_it_has_no_such_table() {
    let src = "[[games.elements]]\ntype = \"rect\"\nid = \"r\"\ntiles = { image_scale = 0.5 }\n\
               [[games.elements]]\ntype = \"later\"\nid = \"l\"\ntiles = { image_scale = 0.5 }\n\
               transitions = { zzkey = 1 }\n";
    let (t, _) = ThemeFile::load(src).unwrap();
    let rect = &t.games.elements[0];
    assert!(rect.common().extra.contains_key("tiles") && rect.unread_values().count() == 0, "{rect:?}");
    let Element::Unknown { raw, .. } = &t.games.elements[1] else { panic!() };
    assert!(raw.contains_key("tiles") && raw.contains_key("transitions"), "{raw:?}");
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    let want: Table = toml::from_str(src).unwrap();
    assert_eq!(back["games"]["elements"], want["games"]["elements"]);
}

#[test]
fn grid_tiles_are_read_key_by_key() {
    let src = "[[games.elements]]\ntype = \"grid\"\nid = \"g\"\n\
               tiles = { image_scale = 0.9, background_scale = \"big\", zzkey = 1 }\n";
    let (mut t, notes) = ThemeFile::load(src).unwrap();
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(keys, ["[games] g.tiles.background_scale", "[games] g.tiles.zzkey"]);
    let tiles = |t: &ThemeFile| match &t.games.elements[0] {
        Element::Grid { tiles: Some(tiles), .. } => (**tiles).clone(),
        e => panic!("{e:?}"),
    };
    assert_eq!((tiles(&t).image_scale, tiles(&t).background_scale), (0.9, 1.0), "the rest of the tiles are read");

    // An unrelated edit writes both back as they were.
    t.games.elements[0].common_mut().pos[0] = 0.3;
    t.drop_edited_unread();
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    let written = &back["games"]["elements"][0]["tiles"];
    assert_eq!(written["background_scale"].as_str(), Some("big"));
    assert_eq!(written["zzkey"].as_integer(), Some(1));
    assert_eq!(written["image_scale"].as_float(), Some(0.9));

    // Setting the key that couldn't be read replaces its raw value; the unknown key stays.
    if let Element::Grid { tiles: Some(tiles), .. } = &mut t.games.elements[0] {
        tiles.background_scale = 0.8;
    }
    t.drop_edited_unread();
    assert!(!tiles(&t).unread.contains("background_scale") && tiles(&t).unread.contains("zzkey"));
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    let written = &back["games"]["elements"][0]["tiles"];
    assert_eq!(written["background_scale"].as_float(), Some(0.8));
    assert_eq!(written["zzkey"].as_integer(), Some(1));
}

#[test]
fn a_glow_is_read_key_by_key_and_never_without_its_colour() {
    let src = "[[games.elements]]\ntype = \"grid\"\nid = \"g\"\n\
               selected_glow = { color = \"#ffffff\", blur = 0.03, zzkey = 1 }\n\
               [[games.elements]]\ntype = \"grid\"\nid = \"h\"\nselected_glow = { blur = 0.03, zzkey = 1 }\n";
    let (mut t, notes) = ThemeFile::load(src).unwrap();
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(keys, ["[games] g.selected_glow.zzkey", "[games] h.selected_glow"]);
    let glow = t.games.elements[0].common().selected_glow.as_deref().expect("a glow");
    assert_eq!((glow.color.get(), glow.blur.get()), (crate::theme::model::Color::WHITE, 0.03));
    assert!(t.games.elements[1].common().selected_glow.is_none());

    t.games.elements[0].common_mut().pos[0] = 0.3;
    t.drop_edited_unread();
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    let want: Table = toml::from_str(src).unwrap();
    for i in 0..2 {
        let (back, want) = (&back["games"]["elements"][i], &want["games"]["elements"][i]);
        assert_eq!(back["selected_glow"], want["selected_glow"]);
    }
}

#[test]
fn transitions_are_read_key_by_key_and_so_is_each_of_them() {
    let src = "[[games.elements]]\ntype = \"rect\"\nid = \"r\"\n\
               transitions = { zzkey = 1, appear = 5, focus = { scale = 1.1, zzkey = 2 }, \
               disappear = { opacity = 0.0, easing = \"wobbly\" } }\n";
    let (mut t, notes) = ThemeFile::load(src).unwrap();
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "[games] r.transitions.appear",
            "[games] r.transitions.zzkey",
            "[games] r.transitions.focus.zzkey",
            "[games] r.transitions.disappear.easing",
        ]
    );
    let all = t.games.elements[0].common().transitions.as_deref().expect("transitions").clone();
    assert!(all.appear.is_none());
    assert_eq!(all.focus.as_ref().and_then(|f| f.scale), Some(1.1));
    assert_eq!(all.disappear.as_ref().and_then(|d| d.opacity), Some(0.0));

    t.games.elements[0].common_mut().pos[0] = 0.3;
    t.drop_edited_unread();
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    let src: Table = toml::from_str(src).unwrap();
    let Value::Table(src) = &src["games"]["elements"][0] else { panic!() };
    let (_, want) = written_and_wanted(src);
    assert_eq!(back["games"]["elements"][0]["transitions"], want["transitions"]);
}

#[test]
fn a_rail_entry_is_read_key_by_key_and_never_without_its_key() {
    let src = "[[games.elements]]\ntype = \"rail\"\nid = \"r\"\nentries = [\n\
               { key = \"home\" },\n\
               { key = \"all\", label = \"Everything\", icon = \"star\", zzkey = 1, colour = \"#fff\" },\n]\n\
               [[games.elements]]\ntype = \"rail\"\nid = \"s\"\n\
               entries = [{ key = \"home\" }, { label = \"No key\", zzkey = 1 }]\n";
    let (mut t, notes) = ThemeFile::load(src).unwrap();
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(keys, ["[games] r.entries.1.colour", "[games] r.entries.1.zzkey", "[games] s.entries"]);
    let Element::Rail { entries, .. } = &t.games.elements[0] else { panic!() };
    assert_eq!((entries[1].key.as_str(), entries[1].label(), entries[1].icon()), ("all", "Everything", "star"));
    let Element::Rail { entries, .. } = &t.games.elements[1] else { panic!() };
    assert!(entries.is_empty(), "an entry without its key leaves the whole list unread");

    t.games.elements[0].common_mut().pos[0] = 0.3;
    t.drop_edited_unread();
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    let want: Table = toml::from_str(src).unwrap();
    for i in 0..2 {
        assert_eq!(back["games"]["elements"][i]["entries"], want["games"]["elements"][i]["entries"]);
    }
}

/// Every colour key of every kind, by name.
const COLOUR_KEYS: [(&str, &str); 16] = [
    ("image", "tint"),
    ("image", "overlay"),
    ("text", "background"),
    ("rect", "color"),
    ("carousel", "background"),
    ("textlist", "selector_color"),
    ("datetime", "background"),
    ("rail", "selector_color"),
    ("rail", "background"),
    ("stack", "background"),
    ("helpbar", "background"),
    ("box", "background"),
    ("scroll", "background"),
    ("grid", "item_background"),
    ("rows", "caption_background"),
    ("grid", "tiles.selector_color"),
];

/// An element of `kind` with `gradient` at its colour key `key`, and the value written back
/// at that key.
fn with_gradient(kind: &str, key: &str, gradient: &str) -> (Element, Value) {
    let line = match key.split_once('.') {
        Some((table, key)) => format!("{table} = {{ {key} = {gradient} }}"),
        None => format!("{key} = {gradient}"),
    };
    let e = Element::from_table(toml::from_str(&format!("type = \"{kind}\"\n{line}")).unwrap());
    let back = e.to_table().unwrap();
    let written = match key.split_once('.') {
        Some((table, key)) => back[table][key].clone(),
        None => back[key].clone(),
    };
    (e, written)
}

#[test]
fn a_gradient_in_any_colour_key_of_an_element_keeps_a_key_it_doesnt_know_itself() {
    let gradient = "{ stops = [[\"#000000\", 0.0], [\"#ffffff\", 1.0]], angle = 30.0, zzkey = 1 }";
    for (kind, key) in COLOUR_KEYS {
        let (e, written) = with_gradient(kind, key, gradient);
        let unread: Vec<(String, &Value)> = e.unread_values().map(|(k, u)| (k.to_string(), &u.raw)).collect();
        assert_eq!(unread, [(format!("{key}.zzkey"), &Value::Integer(1))], "{kind}");
        let want: Value = toml::from_str::<Table>(&format!("g = {gradient}")).unwrap()["g"].clone();
        assert_eq!(written, want, "{kind}.{key}: no key is added");
    }
    let e = Element::from_table(toml::from_str(&format!("type = \"rect\"\ncolor = {gradient}")).unwrap());
    let Element::Rect { color: Brush::Gradient(g), .. } = &e else { panic!("{e:?}") };
    assert_eq!((g.stops.len(), g.angle), (2, Some(30.0)));
}

/// A gradient means nothing without its stops: one whose stops can't be read is one value
/// that can't be read, kept and written back as it was, and the key draws as if it were left
/// out (a picture untinted, not made invisible by an empty gradient).
#[test]
fn a_gradient_whose_stops_cant_be_read_is_set_aside_whole() {
    for gradient in [
        "{ stop = [[\"#ffffff\", 0.0], [\"#ffffff\", 1.0]] }",
        "{ stops = 5, angle = 30 }",
        "{ stops = [], zzkey = 1 }",
        "{ angle = 30, zzkey = 1 }",
    ] {
        for (kind, key) in COLOUR_KEYS {
            let (e, written) = with_gradient(kind, key, gradient);
            let raw: Value = toml::from_str::<Table>(&format!("g = {gradient}")).unwrap()["g"].clone();
            let unread: Vec<(String, &Value)> = e.unread_values().map(|(k, u)| (k.to_string(), &u.raw)).collect();
            assert_eq!(unread, [(key.to_string(), &raw)], "{kind}.{key} = {gradient}");
            assert_eq!(written, raw, "{kind}.{key} = {gradient}");
        }
    }
    let (e, _) = with_gradient("image", "tint", "{ stop = [[\"#ffffff\", 0.0]] }");
    assert!(matches!(e, Element::Image { tint: None, .. }), "{e:?}");
    let (e, _) = with_gradient("grid", "item_background", "{ stop = [[\"#ffffff\", 0.0]] }");
    assert!(e.common().item_background.is_none());

    // One left empty on purpose reads as before.
    for gradient in ["{}", "{ angle = 30 }"] {
        let (e, _) = with_gradient("rect", "color", gradient);
        assert_eq!(e.unread_values().count(), 0, "{gradient}");
        assert!(matches!(&e, Element::Rect { color: Brush::Gradient(g), .. } if g.stops.is_empty()), "{e:?}");
    }
}

/// A table read key by key is read up to three times by the table it is in, so the ones that
/// hold more such tables (grid tiles, transitions) are read apart from the element, and those
/// inside them apart from them. A stranger's theme with a wrong key at each level and a long
/// value at the deepest (past the 4 MB a file may be, so read as a table) must still load at
/// once: a long gradient, a long one whose stops are misspelt (nothing trims those), and a long
/// value in a transition.
#[test]
fn a_wrong_key_at_every_level_of_an_elements_tables_costs_little() {
    let stops = (0..200_000).map(|i| format!("[\"#000000\", {}]", i as f32 / 2e5)).collect::<Vec<_>>().join(",");
    let src = format!(
        "[[games.elements]]\ntype = \"grid\"\nid = \"g\"\nopacity = \"half\"\n\
         tiles = {{ imge_scale = 0.9, selector_color = {{ stops = [{stops}], zzkey = 1 }} }}\n\
         [[games.elements]]\ntype = \"grid\"\nid = \"h\"\nopacity = \"half\"\n\
         tiles = {{ image_scale = 0.9, zz_t = 1, selector_color = {{ stop = [{stops}], zz_g = 1 }} }}\n\
         [[games.elements]]\ntype = \"rect\"\nid = \"r\"\nopacity = \"half\"\n\
         transitions = {{ zz = 1, focus = {{ scale = 1.1, zz = [{stops}] }} }}\n"
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(ThemeFile::load_table(&toml::from_str(&src).unwrap()));
    });
    let (t, notes) = rx.recv_timeout(std::time::Duration::from_secs(30)).expect("loaded").unwrap();
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "[games] g.tiles.selector_color.stops",
            "[games] g.opacity",
            "[games] g.tiles.imge_scale",
            "[games] g.tiles.selector_color.zzkey",
            "[games] h.opacity",
            "[games] h.tiles.selector_color",
            "[games] h.tiles.zz_t",
            "[games] r.opacity",
            "[games] r.transitions.zz",
            "[games] r.transitions.focus.zz",
        ]
    );
    let Element::Grid { tiles: Some(tiles), .. } = &t.games.elements[0] else { panic!() };
    let Some(Brush::Gradient(g)) = &tiles.selector_color else { panic!("{tiles:?}") };
    assert_eq!(g.stops.len(), crate::theme::model::limits::STOPS);
    let Element::Grid { tiles: Some(tiles), .. } = &t.games.elements[1] else { panic!() };
    assert_eq!((tiles.image_scale, &tiles.selector_color), (0.9, &None));
    let whole = &tiles.unread.iter().find(|(k, _)| *k == "selector_color").expect("set aside whole").1.raw;
    assert_eq!(whole.get("stop").and_then(Value::as_array).map(Vec::len), Some(200_000));
    let focus = t.games.elements[2].common().transitions.as_ref().and_then(|t| t.focus.as_ref()).expect("focus");
    assert_eq!(focus.scale, Some(1.1));
}

/// The same long value costs about as much deep in an element's tables as among the element's
/// own keys. Timed against each other, the quickest of a few rounds taken in turn, so the
/// machine's load weighs on both alike.
#[test]
fn a_long_value_deep_in_an_elements_tables_costs_what_it_does_at_its_top() {
    let long = (0..200_000).map(|i| format!("[\"#000000\", {}]", i as f32 / 2e5)).collect::<Vec<_>>().join(",");
    let grid = |keys: String| -> Table {
        toml::from_str(&format!("[[games.elements]]\ntype = \"grid\"\nopacity = \"half\"\n{keys}\n")).unwrap()
    };
    let themes = [
        grid(format!("zz = [{long}]")),
        grid(format!("tiles = {{ zz_t = 1, selector_color = {{ stop = [{long}], zz_g = 1 }} }}")),
        grid(format!("tiles = {{ selector_color = {{ stops = [[\"#000000\", 0.0]], zz = [{long}] }} }}")),
        grid(format!("transitions = {{ zz = 1, focus = {{ scale = 1.1, zz = [{long}] }} }}")),
    ];
    let mut best = [f64::MAX; 4];
    for _ in 0..3 {
        for (best, theme) in best.iter_mut().zip(&themes) {
            let start = std::time::Instant::now();
            let loaded = ThemeFile::load_table(theme);
            *best = best.min(start.elapsed().as_secs_f64());
            loaded.unwrap();
        }
    }
    let [top, deep @ ..] = best;
    for (i, secs) in deep.into_iter().enumerate() {
        assert!(secs < 2.5 * top, "theme {}: {secs:.2} s against {top:.2} s", i + 1);
    }
}

#[test]
fn a_gradient_outside_elements_is_still_read_as_one_value() {
    let src = "[desktop]\ntile_fill = { stops = [[\"#000000\", 0.0], [\"#ffffff\", 1.0]], zzkey = 1 }\n";
    let (t, notes) = ThemeFile::load(src).unwrap();
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(keys, ["[desktop] tile_fill"]);
    assert_eq!(t.desktop.tile_fill, None);
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    let want: Table = toml::from_str(src).unwrap();
    assert_eq!(back["desktop"]["tile_fill"], want["desktop"]["tile_fill"]);
}

#[test]
fn numbers_keep_their_short_form_through_the_lenient_writers() {
    let src = "[[games.elements]]\ntype = \"image\"\nblur = 0.022\nopacity = 0.6\nstyle_note = 1\n";
    let t = ThemeFile::parse(src).unwrap();
    let text = toml::to_string(&t).unwrap();
    assert!(text.contains("blur = 0.022") && text.contains("opacity = 0.6"), "{text}");
}

/// `depth` containers of `kind`, each inside the one before and each with the line `bad`,
/// under `[[<at>]]`.
fn nested(at: &str, kind: &str, bad: &str, depth: usize) -> String {
    let mut src = String::new();
    let mut path = at.to_string();
    for d in 0..depth {
        src.push_str(&format!("[[{path}]]\ntype = \"{kind}\"\nid = \"c{d}\"\n{bad}\n\n"));
        path.push_str(".children");
    }
    src
}

/// Parse `src` on a thread that must finish within a second.
fn parse_in_time(src: String) -> ThemeFile {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(ThemeFile::parse(&src));
    });
    rx.recv_timeout(std::time::Duration::from_secs(1)).expect("read in time").unwrap()
}

#[test]
fn a_deep_tree_with_a_wrong_key_at_every_level_reads_in_time() {
    // 30 levels is about as deep as the nesting limit lets elements go. Each level's table is
    // read key by key, and the children must not be read again for that.
    let t = parse_in_time(nested("games.elements", "stack", "gap = \"wide\"", 30));
    let mut levels = 0;
    let mut el = t.games.elements.first();
    while let Some(Element::Stack { children, common, .. }) = el {
        assert!(common.unread.contains("gap"), "level {levels}");
        levels += 1;
        el = children.first();
    }
    assert_eq!(levels, 30);
    assert_eq!(ThemeFile::parse(&t.to_theme_toml(None).unwrap()).unwrap(), t);

    // A desktop page from a newer Lodestar whose boxes all have a key this one reads as the
    // wrong type: the part falls back as a whole, but just as quickly.
    let src = nested("desktop.views.page.elements", "box", "gap = \"wide\"", 20);
    let t = parse_in_time(src);
    assert!(t.desktop.views.get(crate::theme::model::DeskPart::Page).is_none());
    assert_eq!(ThemeFile::parse(&t.to_theme_toml(None).unwrap()).unwrap(), t);
}

#[test]
fn rects_stacks_and_images_keep_a_shadow_and_a_text_names_its_style_shadow() {
    for kind in ["rect", "stack", "image"] {
        for shadow in ["\"#00000080\"", "{ color = \"#000000aa\", blur = 0.02, offset = [0, 0.01], spread = 0.004 }"] {
            let src = format!("[[games.elements]]\ntype = \"{kind}\"\nshadow = {shadow}\n");
            let t = ThemeFile::parse(&src).unwrap();
            let e = &t.games.elements[0];
            let read = match e {
                Element::Rect { shadow, .. } | Element::Stack { shadow, .. } | Element::Image { shadow, .. } => shadow,
                e => panic!("{e:?}"),
            };
            assert!(read.is_some() && e.common().extra.is_empty() && e.common().unread.is_empty(), "{kind}");
            let text = t.to_theme_toml(None).unwrap();
            let written = if shadow.starts_with('{') { "shadow = { blur = 0.02, " } else { shadow };
            assert!(text.contains(written), "{kind}: {text}");
            assert_eq!(ThemeFile::parse(&text).unwrap(), t, "{kind}");
        }
    }
    let t = ThemeFile::parse("[[games.elements]]\ntype = \"text\"\nshadow = \"#000000\"\n").unwrap();
    let c = t.games.elements[0].common();
    assert!(c.extra.is_empty());
    assert!(c.unread.iter().any(|(k, u)| k == "shadow" && u.reason.contains("style.shadow")), "{:?}", c.unread);
    assert!(t.to_theme_toml(None).unwrap().contains("shadow = \"#000000\""));
}

#[test]
fn every_background_is_a_colour_or_a_gradient() {
    use crate::theme::model::Brush;
    for kind in ["text", "datetime", "carousel", "rail", "helpbar"] {
        for (bg, gradient) in [("\"#102030\"", false), ("{ stops = [[\"#000000\", 0], [\"#ffffff\", 1]] }", true)] {
            let src = format!("[games]\nbackground = {bg}\n[[games.elements]]\ntype = \"{kind}\"\nbackground = {bg}\n");
            let t = ThemeFile::parse(&src).unwrap();
            let e = t.games.elements[0].to_table().unwrap();
            let read: Brush = e["background"].clone().try_into().unwrap();
            assert_eq!(read.gradient().is_some(), gradient, "{kind}");
            assert!(t.games.elements[0].common().unread.is_empty(), "{kind}");
            assert_eq!(t.games.background.as_ref().map(Brush::gradient).map(|g| g.is_some()), Some(gradient));
            assert_eq!(ThemeFile::parse(&t.to_theme_toml(None).unwrap()).unwrap(), t, "{kind}");
        }
    }
}

#[test]
fn a_selector_colour_is_a_colour_or_a_gradient() {
    use crate::theme::model::Brush;
    let src = "[[games.elements]]\ntype = \"textlist\"\nselector_color = \"#ff0000\"\n\
               [[games.elements]]\ntype = \"rail\"\nselector_color = { stops = [[\"#000000\", 0], [\"#ffffff\", 1]] }\n\
               [[games.elements]]\ntype = \"grid\"\ntiles = { selector_color = \"#00ff00\" }\n";
    let t = ThemeFile::parse(src).unwrap();
    let brushes: Vec<Brush> = match &t.games.elements[..] {
        [
            Element::TextList { selector_color: Some(a), .. },
            Element::Rail { selector_color: Some(b), .. },
            Element::Grid { tiles: Some(tiles), .. },
        ] => {
            vec![a.clone(), b.clone(), tiles.selector_color.clone().unwrap()]
        }
        els => panic!("{els:?}"),
    };
    assert_eq!(brushes.iter().map(|b| b.gradient().is_some()).collect::<Vec<_>>(), [false, true, false]);
    assert_eq!(ThemeFile::parse(&t.to_theme_toml(None).unwrap()).unwrap(), t);
}

#[test]
fn grid_columns_are_a_number_or_fit() {
    use crate::theme::model::Columns;
    let columns = |v: &str| {
        let t = ThemeFile::parse(&format!("[[games.elements]]\ntype = \"grid\"\ncolumns = {v}\n")).unwrap();
        let Element::Grid { columns, common, .. } = &t.games.elements[0] else { panic!() };
        assert_eq!(ThemeFile::parse(&t.to_theme_toml(None).unwrap()).unwrap(), t, "{v}");
        (*columns, common.unread.is_empty())
    };
    assert_eq!(columns("4"), (Columns::Count(4), true));
    assert_eq!(columns("\"fit\""), (Columns::Fit, true));
    assert_eq!((Columns::Count(4).count(), Columns::Fit.count()), (4, 6));
    assert!(!columns("\"wide\"").1, "another word is a value that can't be read");
}

#[test]
fn children_of_the_wrong_shape_are_one_unread_key() {
    let src = "[[games.elements]]\ntype = \"stack\"\nchildren = 5\n\n[[games.elements]]\ntype = \"grid\"\nitem_elements = [1]\n";
    let t = ThemeFile::parse(src).unwrap();
    assert!(t.games.elements[0].common().unread.contains("children"));
    assert!(t.games.elements[1].common().unread.contains("item_elements"));
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back["games"]["elements"][0]["children"].as_integer(), Some(5));
    assert_eq!(back["games"]["elements"][1]["item_elements"][0].as_integer(), Some(1));
    // On a kind without children, `children` is an unknown key like any other.
    let t = ThemeFile::parse("[[games.elements]]\ntype = \"text\"\nchildren = []\n").unwrap();
    assert!(t.games.elements[0].common().extra.contains_key("children"));
}

#[test]
fn a_copy_for_drawing_leaves_out_what_drawing_never_reads() {
    let table = |keys: &str| -> Element { Element::from_table(toml::from_str(keys).unwrap()) };
    let drawn = "type = \"text\"\nid = \"a\"\ntext = \"Words\"\ntooltip = \"Tip\"\nvisible_if = \"{game.name}\"\n\
                 style = { color = \"#ff0000\" }\n";
    let more = "name = \"Label\"\naction = \"play\"\nunknown = 1\npos = \"nowhere\"\n\
                states = [{ when = \"{self.hovered}\", set = { opacity = 0.5 } }]\n";
    let whole = table(&format!("{}{more}", drawn.replace(" }\n", ", nothing = 2 }\n")));
    assert_eq!(whole.unread_values().count(), 2);
    assert_eq!(whole.for_drawing(), table(drawn));
}
