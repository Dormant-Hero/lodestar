use super::super::super::doc::Doc;
use super::super::Nest;
use super::*;
use crate::theme::Color;

const THEME: &str = r##"
[palette]
accent = "#4c8dff"

[[games.elements]]
type = "carousel"
id = "shelf"
visible_items = 999
corner_radius = 0.01
item_text_style = "title"

[[games.elements]]
type = "text"
id = "title"
text = "{game.name}"
max_lines = 2

[[games.elements]]
type = "rect"
id = "panel"
opacity = "half"

[[games.elements]]
type = "stack"
id = "info"

[[games.elements.children]]
type = "text"
id = "year"
text = "{game.year}"

[aspects."4:3".games.title]
z = 4
"##;

const SHELF: usize = 0;
const TITLE: usize = 1;
const PANEL: usize = 2;
const SHAPE: &str = "4:3";

fn doc(text: &str) -> Doc {
    Doc::new("t".into(), "/nonexistent/keys".into(), text).expect("a theme")
}

fn lodestar() -> Doc {
    doc(include_str!("../../../../../../assets/themes/lodestar.toml"))
}

fn set(doc: &mut Doc, layer: &Layer, top: usize, key: &str, value: Value, gesture: u64) -> Vec<String> {
    let note = note_key(&doc.file, ViewKind::Games, &ElPath::top(top), key);
    let mut out = Ok(vec![]);
    doc.change_key(&note, gesture, "Change a setting", |f| {
        out = set_key(f, layer, ViewKind::Games, &ElPath::top(top), key, Some(value));
    });
    out.expect("set")
}

fn element(doc: &Doc, top: usize) -> Table {
    doc.file.games.elements[top].to_table().expect("a table")
}

fn float(v: f64) -> Value {
    Value::Float(v)
}

#[test]
fn a_set_is_held_to_the_models_range_and_undone_to_the_same_bytes() {
    let mut doc = lodestar();
    let shelf = doc.file.games.elements.iter().position(|e| e.common().name == "shelf").expect("the shelf");
    let before = doc.text().expect("text");
    set(&mut doc, &Layer::Base, shelf, "visible_items", Value::Integer(999), 1);
    assert_eq!(element(&doc, shelf).get("visible_items"), Some(&float(50.0)), "typed 999, stored the most it takes");
    set(&mut doc, &Layer::Base, shelf, "item_text_style.font_size", float(0.05), 2);
    assert!(doc.undo() && doc.undo());
    assert_eq!(doc.text().expect("text"), before, "set then undone is the file it was");
}

#[test]
fn one_gesture_is_one_undo_step_and_two_are_two() {
    let mut doc = doc(THEME);
    let start = doc.text().expect("text");
    // One drag: every frame of it is the same gesture.
    for z in [1.0, 2.0, 3.0] {
        set(&mut doc, &Layer::Base, TITLE, "z", float(z), 7);
    }
    assert!(doc.undo());
    assert_eq!(doc.text().expect("text"), start, "the whole drag goes in one step");
    // Two clicks on one checkbox, and two stretches of typing in one field, are two each.
    set(&mut doc, &Layer::Base, TITLE, "visible", Value::Boolean(false), 8);
    set(&mut doc, &Layer::Base, TITLE, "visible", Value::Boolean(true), 9);
    set(&mut doc, &Layer::Base, TITLE, "text", Value::String("A".into()), 10);
    set(&mut doc, &Layer::Base, TITLE, "text", Value::String("AB".into()), 11);
    for _ in 0..4 {
        assert!(doc.undo());
    }
    assert_eq!(doc.text().expect("text"), start);
    assert!(!doc.undo(), "four steps, no more");
}

#[test]
fn a_set_in_a_layer_writes_only_what_differs_from_the_theme_itself() {
    let mut doc = doc(THEME);
    let shape = Layer::Aspect(SHAPE.into());
    set(&mut doc, &shape, TITLE, "max_lines", Value::Integer(3), 1);
    let patch = &doc.file.aspects[SHAPE].games["title"];
    assert_eq!(patch.keys().collect::<Vec<_>>(), ["max_lines", "z"]);
    assert_eq!(patch["max_lines"], Value::Integer(3));

    // A layer can't take away what the theme itself sets: it says so, and the theme keeps it.
    let mut lost = Ok(vec![]);
    doc.change("Take it out", |f| lost = set_key(f, &shape, ViewKind::Games, &ElPath::top(TITLE), "max_lines", None));
    assert_eq!(lost, Ok(vec!["max_lines".to_string()]));

    let mut back = Ok(vec![]);
    doc.change("Reset", |f| back = reset_key(f, &shape, ViewKind::Games, &ElPath::top(TITLE), "max_lines"));
    assert_eq!(back, Ok(vec![]));
    assert_eq!(doc.file.aspects[SHAPE].games["title"].keys().collect::<Vec<_>>(), ["z"], "back to the theme's own");
    doc.change("Reset", |f| back = reset_key(f, &Layer::Base, ViewKind::Games, &ElPath::top(TITLE), "max_lines"));
    assert_eq!(element(&doc, TITLE).get("max_lines"), None, "the theme itself goes back to the default");
}

#[test]
fn a_part_inside_a_stack_is_set_through_its_parent() {
    let mut doc = doc(THEME);
    let year = ElPath::top(3).child(Nest::Children, 0);
    let mut out = Ok(vec![]);
    doc.change("Lines", |f| {
        out = set_key(f, &Layer::Base, ViewKind::Games, &year, "max_lines", Some(Value::Integer(4)))
    });
    assert_eq!(out, Ok(vec![]));
    let t = doc.file.games.elements[3].children()[0].to_table().expect("a table");
    assert_eq!(t.get("max_lines"), Some(&Value::Integer(4)));
    assert_eq!(note_key(&doc.file, ViewKind::Games, &year, "max_lines"), "[games] info/year.max_lines");
}

#[test]
fn setting_a_key_forgets_what_opening_the_theme_held_there() {
    let mut doc = doc(THEME);
    let held = |d: &Doc| d.opened.iter().filter(|n| n.key == "[games] shelf.visible_items").count();
    assert_eq!(held(&doc), 1, "{:?}", doc.opened);
    set(&mut doc, &Layer::Base, SHELF, "visible_items", Value::Integer(30), 1);
    assert_eq!(held(&doc), 0);
    assert!(!doc.opened.iter().any(|n| n.key.starts_with("[games] shelf.visible_items")));
}

#[test]
fn a_value_that_couldnt_be_read_is_gone_once_the_key_is_set_even_to_its_default() {
    let mut doc = doc(THEME);
    assert!(doc.text().expect("text").contains("\"half\""));
    set(&mut doc, &Layer::Base, PANEL, "opacity", float(1.0), 1);
    let text = doc.text().expect("text");
    assert!(!text.contains("half") && !text.contains("opacity"), "{text}");
    // In a layer the theme's own value that can't be read would be written back over the change.
    let mut out = Ok(vec![]);
    let mut doc = self::doc(THEME);
    doc.change("x", |f| {
        out =
            set_key(f, &Layer::Aspect(SHAPE.into()), ViewKind::Games, &ElPath::top(PANEL), "opacity", Some(float(0.5)))
    });
    assert_eq!(out, Err(Refused("The theme itself can't read this setting; fix it there first.".into())));
}

/// A grid whose tiles hold a key Lodestar doesn't know, and one it can't read.
const GRID: &str = r##"
[[games.elements]]
type = "grid"
id = "grid"
tiles = { image_scale = 0.9, zzkey = 1 }

[[games.elements]]
type = "grid"
id = "typo"
tiles = { background_scale = "big" }
"##;

fn tiles(e: &Element) -> &crate::theme::GridTiles {
    match e {
        Element::Grid { tiles: Some(t), .. } => t,
        e => panic!("{e:?}"),
    }
}

/// Every value of `t` that isn't a table, by its dotted key.
fn leaves(t: &Table) -> Vec<(String, &Value)> {
    let mut out = vec![];
    for (k, v) in t {
        match v {
            Value::Table(inner) => out.extend(leaves(inner).into_iter().map(|(at, v)| (format!("{k}.{at}"), v))),
            v => out.push((k.clone(), v)),
        }
    }
    out
}

/// For each table inside an element that is read key by key: the table as the theme writes
/// it, with a key Lodestar doesn't know, and a key of the table a variant, a screen shape or a
/// console look sets.
#[test]
fn a_layer_sets_a_key_of_a_table_beside_a_key_the_table_cant_read() {
    use crate::library::{Collection, CollectionKind};
    let console = Collection { kind: CollectionKind::Platform("x".into()), name: "X".into() };
    for layer in [Layer::Variant("V".into()), Layer::Aspect(SHAPE.into()), Layer::Console("platform:x".into())] {
        let (coll, variant, shape) = match &layer {
            Layer::Variant(v) => (None, Some(v.as_str()), None),
            Layer::Aspect(a) => (None, None, Some(a.as_str())),
            Layer::Console(_) => (Some(&console), None, None),
            Layer::Base => unreachable!("a layer"),
        };
        for (kind, own, key, value) in [
            ("grid", "tiles = { image_scale = 0.9, zzkey = 1 }", "tiles.background_scale", float(0.8)),
            ("grid", "selected_glow = { color = \"#ffffff\", zzkey = 1 }", "selected_glow.blur", float(0.05)),
            (
                "rect",
                "transitions = { zzkey = 1, appear = { opacity = 0.0 } }",
                "transitions.appear.delay_ms",
                Value::Integer(90),
            ),
            (
                "rect",
                "transitions = { focus = { scale = 1.1, zzkey = 1 } }",
                "transitions.focus.duration_ms",
                Value::Integer(90),
            ),
        ] {
            let mut doc = doc(&format!("[[games.elements]]\ntype = \"{kind}\"\nid = \"e\"\n{own}\n"));
            set(&mut doc, &layer, 0, key, value.clone(), 1);
            let own: Table = toml::from_str(own).expect("a table");
            let (table, inner) = key.split_once('.').expect("a key inside a table");
            // The layer holds that key alone; the theme's own table keeps its values and the key
            // it can't read (beside the defaults it is written with).
            let patch = &layer.set(&doc.file).expect("the layer").games["e"];
            assert_eq!(patch.keys().collect::<Vec<_>>(), [table], "{layer:?} {key}");
            assert_eq!(patch[table].as_table().map(Table::len), Some(1), "{layer:?} {key}: {patch}");
            assert_eq!(value_at(patch, key), Some(&value), "{layer:?} {key}");
            let saved: Table = toml::from_str(&doc.text().expect("text")).expect("a theme");
            let saved = saved["games"]["elements"][0][table].as_table().expect("a table");
            for (at, v) in leaves(own[table].as_table().expect("a table")) {
                assert_eq!(value_at(saved, &at), Some(v), "{layer:?} {key}: saved {table}.{at}");
            }
            // The layer draws its value with the rest of the theme's table.
            let p = crate::theme::render::prepare_view_for(&doc.file, ViewKind::Games.into(), coll, variant, shape)
                .expect("the view");
            let drawn = p.view.elements[0].to_table().expect("a table");
            assert_eq!(value_at(&drawn, key), Some(&value), "{layer:?} {key}");
            let drawn = drawn[table].as_table().expect("a table");
            for (at, v) in leaves(own[table].as_table().expect("a table")).into_iter().filter(|(at, _)| at != inner) {
                assert_eq!(value_at(drawn, &at), Some(v), "{layer:?} {key}: the theme's {table}.{at}");
            }
        }
    }

    // A value of the theme's own that can't be read still can't be changed in a layer.
    let shape = Layer::Aspect(SHAPE.into());
    let mut doc = doc(GRID);
    let mut out = Ok(vec![]);
    doc.change("x", |f| {
        out = set_key(f, &shape, ViewKind::Games, &ElPath::top(1), "tiles.background_scale", Some(float(0.5)))
    });
    assert_eq!(out, Err(Refused("The theme itself can't read this setting; fix it there first.".into())));
}

/// A layer's values that a table inside the element can't read stay in the layer through an
/// edit of another key, and the layer shows them as kept, as the theme's own are.
#[test]
fn a_layer_keeps_the_values_its_tables_cant_read_through_an_edit() {
    let mut doc = doc(r##"
[[games.elements]]
type = "grid"
id = "g"
tiles = { image_scale = 0.7, background_scale = 1.2 }
item_text_style = { font_size = 0.03 }

[variants.V.games.g]
tiles = { image_scale = 0.8, background_scale = "big", zzkey = 3 }
item_text_style = { font_size = "big", font_weight = 700, zzkey = 1 }
"##);
    let layer = Layer::Variant("V".into());
    let kept = |doc: &Doc| -> Vec<String> {
        let shown = super::super::shown_in_layer(&doc.file, &layer, ViewKind::Games, &doc.file.games.elements[0]);
        shown.unread_values().map(|(k, _)| k.to_string()).collect()
    };
    let patch = |doc: &Doc| layer.set(&doc.file).expect("the layer").games["g"].clone();
    let before = patch(&doc);
    let all = [
        "item_text_style.font_size",
        "item_text_style.font_weight",
        "item_text_style.zzkey",
        "tiles.background_scale",
        "tiles.zzkey",
    ];
    assert_eq!(kept(&doc), all);

    set(&mut doc, &layer, 0, "opacity", float(0.25), 1);
    let after = patch(&doc);
    assert_eq!(after["opacity"], float(0.25));
    for table in ["tiles", "item_text_style"] {
        assert_eq!(after[table], before[table], "{table}");
    }
    assert_eq!(kept(&doc), all);

    // Setting one of them in the layer takes the place of its kept value, and only of that.
    set(&mut doc, &layer, 0, "tiles.background_scale", float(0.9), 2);
    let after = patch(&doc);
    assert_eq!(after["tiles"]["background_scale"], float(0.9));
    assert_eq!(after["tiles"]["zzkey"], Value::Integer(3));
    assert_eq!(kept(&doc).len(), all.len() - 1);
}

#[test]
fn the_theme_itself_sets_or_resets_a_key_of_a_table_and_keeps_what_it_cant_read() {
    let mut doc = doc(GRID);
    set(&mut doc, &Layer::Base, 0, "tiles.image_scale", float(0.5), 1);
    let t = tiles(&doc.file.games.elements[0]);
    assert_eq!(t.image_scale, 0.5);
    assert!(t.unread.contains("zzkey"));
    assert_eq!(element(&doc, 0)["tiles"]["zzkey"], Value::Integer(1));

    let mut out = Ok(vec![]);
    doc.change("Use the default", |f| {
        out = reset_key(f, &Layer::Base, ViewKind::Games, &ElPath::top(1), "tiles.background_scale")
    });
    assert_eq!(out, Ok(vec![]));
    assert!(tiles(&doc.file.games.elements[1]).unread.is_empty());
    assert!(!doc.text().expect("text").contains("big"));
}

#[test]
fn a_key_inside_a_short_form_switches_it_to_the_long_form_first() {
    let mut doc = doc(THEME);
    set(&mut doc, &Layer::Base, SHELF, "corner_radius.top_left", float(0.02), 1);
    let corners = |v: [f64; 4]| Value::Array(v.into_iter().map(float).collect());
    assert_eq!(element(&doc, SHELF)["corner_radius"], corners([0.02, 0.01, 0.01, 0.01]));
    set(&mut doc, &Layer::Base, SHELF, "item_text_style.font_size", float(0.03), 2);
    let style = element(&doc, SHELF)["item_text_style"].as_table().expect("the long form").clone();
    assert_eq!(style.get("based_on"), Some(&Value::String("title".into())), "{style:?}");
    assert_eq!(style.get("font_size"), Some(&float(0.03)));
}

#[test]
fn a_new_id_takes_the_changes_layers_make_with_it() {
    let mut doc = doc(THEME);
    set(&mut doc, &Layer::Base, TITLE, "id", Value::String("heading".into()), 1);
    assert_eq!(doc.file.games.elements[TITLE].common().id, "heading");
    assert_eq!(doc.file.aspects[SHAPE].games.keys().collect::<Vec<_>>(), ["heading"]);
    assert!(doc.undo(), "one step");
    assert_eq!(doc.file.aspects[SHAPE].games.keys().collect::<Vec<_>>(), ["title"]);
    assert_eq!(doc.file.games.elements[TITLE].common().id, "title");

    let mut out = Ok(vec![]);
    doc.change("x", |f| {
        out = set_key(f, &Layer::Base, ViewKind::Games, &ElPath::top(TITLE), "id", Some(Value::String("shelf".into())))
    });
    assert_eq!(
        out,
        Err(Refused("Two elements on the Games screen have the id “shelf”: give one of them another.".into()))
    );
    doc.change("x", |f| {
        out = set_key(
            f,
            &Layer::Aspect(SHAPE.into()),
            ViewKind::Games,
            &ElPath::top(TITLE),
            "name",
            Some(Value::String("n".into())),
        )
    });
    assert_eq!(out, Err(Refused("Only the theme itself names its elements.".into())));
}

#[test]
fn a_section_key_is_set_alone_and_undone_to_the_same_bytes() {
    let mut doc = lodestar();
    let before = doc.text().expect("text");
    let mut out = Ok(());
    doc.change_key("desktop.window_radius", 1, "Corners", |f| {
        out = set_section_key(f, "desktop.window_radius", Some(float(12.0)))
    });
    assert_eq!(out, Ok(()));
    let mut direct = lodestar();
    direct.change("Corners", |f| f.desktop.window_radius = Some(12.0));
    assert_eq!(doc.text().expect("text"), direct.text().expect("text"), "as if the field itself were set");
    doc.change_key("desktop.controls.button.height", 2, "Height", |f| {
        out = set_section_key(f, "desktop.controls.button.height", Some(float(30.0)))
    });
    assert_eq!(out, Ok(()));
    assert_eq!(doc.file.desktop.controls.looks.get("button").and_then(|c| c.height), Some(30.0), "a map's entry");
    assert!(doc.undo() && doc.undo());
    assert_eq!(doc.text().expect("text"), before);
    doc.change("Id", |f| out = set_section_key(f, "theme.id", Some(Value::String("x".into()))));
    assert!(out.is_err(), "Lodestar writes the theme's id");
}

/// A theme of the current format holding keys an older format spelt the same way, which the
/// upgrader would rewrite if it ran.
const CURRENT: &str = r##"
[theme]
format = 3
name = "Current"
version = "1.2"

[[games.elements]]
type = "textlist"
id = "list"
margin = 10
item_padding = 4

[[games.elements]]
type = "badges"
id = "badges"
margin = 3
badge_gap = 7

[[games.elements]]
type = "text"
name = "Title"
text = "{game.name}"

[[games.elements]]
type = "image"
id = "art"
path = "art.png"
fade_ms = 100
fade = 2.0

[[games.elements]]
type = "rect"
id = "panel"
radius = 9
corner_radius = 2
"##;

/// `key` set to `value` through `set_section_key` and through the model's own field (`direct`)
/// give the same saved text.
fn section_edit_matches(text: &str, key: &str, value: Value, direct: impl FnOnce(&mut ThemeFile)) -> bool {
    let mut through = doc(text);
    let mut out = Ok(());
    through.change_key(key, 1, "Edit", |f| out = set_section_key(f, key, Some(value)));
    assert_eq!(out, Ok(()));
    let mut field = doc(text);
    field.change("Edit", direct);
    through.text().expect("text") == field.text().expect("text")
}

#[test]
fn a_section_key_leaves_the_rest_of_a_current_theme_as_it_was() {
    let red = Color::parse("#ff0000").expect("a colour");
    assert!(section_edit_matches(CURRENT, "palette.accent", Value::String("#ff0000".into()), |f| {
        f.palette.accent = red
    }));
    assert!(section_edit_matches(CURRENT, "desktop.window_radius", float(12.0), |f| {
        f.desktop.window_radius = Some(12.0)
    }));
}

#[test]
fn a_section_key_leaves_the_rest_of_every_built_in_as_it_was() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/themes");
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the built-in themes").flatten().map(|f| f.path()).collect();
    files.sort();
    let mut wrong = vec![];
    for f in files.iter().filter(|f| f.extension().is_some_and(|x| x == "toml")) {
        let text = std::fs::read_to_string(f).expect("a theme");
        if !section_edit_matches(&text, "desktop.window_radius", float(12.0), |f| f.desktop.window_radius = Some(12.0))
        {
            wrong.push(f.display().to_string());
        }
    }
    assert_eq!(files.len(), 10);
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The imported themes live outside the repository (`LODESTAR_IMPORTS`), so this runs only
/// when asked for.
#[test]
#[ignore = "needs the imported themes: LODESTAR_IMPORTS=<folder> cargo test --release -- --ignored"]
fn a_section_key_leaves_the_rest_of_every_import_as_it_was() {
    let dir = std::env::var("LODESTAR_IMPORTS").expect("LODESTAR_IMPORTS names the imported themes' folder");
    let mut folders: Vec<_> =
        std::fs::read_dir(dir).expect("a folder").flatten().map(|f| f.path()).filter(|f| f.is_dir()).collect();
    folders.sort();
    let mut wrong = vec![];
    for f in &folders {
        let text = std::fs::read_to_string(f.join("theme.toml")).expect("a theme");
        if !section_edit_matches(&text, "desktop.window_radius", float(12.0), |f| f.desktop.window_radius = Some(12.0))
        {
            wrong.push(f.display().to_string());
        }
    }
    assert_eq!(folders.len(), 84);
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_setting_inside_a_value_that_isnt_a_table_says_why_it_cant_be_set_and_changes_nothing() {
    let cases = [
        ("[desktop]\nframe = 5\n", "“frame” in [desktop] holds 5"),
        ("[desktop.frame]\ninset = \"x\"\n", "“inset” in [desktop.frame] holds \"x\""),
    ];
    for (text, why) in cases {
        let doc = Doc::new("t".into(), "/nonexistent/keys".into(), text).expect("a theme");
        let mut file = doc.file.clone();
        let out = set_section_key(&mut file, "desktop.frame.inset.corner_radius", Some(Value::Float(16.0)));
        let said = out.expect_err("refused").0;
        assert!(said.starts_with("Window corners can't be set: ") && said.contains(why), "{said}");
        assert!(said.contains("Theme file page"), "where to fix it: {said}");
        assert_eq!(file, doc.file, "nothing changed");
        let out = set_section_key(&mut file, "desktop.frame.inset.corner_radius", None);
        assert!(out.is_ok() && file == doc.file, "nothing to take out: {text}");
    }
}
