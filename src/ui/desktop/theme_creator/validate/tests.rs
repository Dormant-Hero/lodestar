use super::*;
use crate::theme::model::limits::NOTES;

fn add(listed: &mut Listed, level: Level, text: String) {
    listed.add(level, || Finding { level, text, at: None, key: None });
}

const PLACES: &str = r##"
[[games.elements]]
type = "stack"
id = "info"

[[games.elements.children]]
type = "text"
id = "year"
text = "{game.year}"

[[games.elements.children]]
type = "text"
text = "{game.name}"

[[games.elements.item_elements]]
type = "text"
text = "{item.name}"

[[games.elements]]
type = "carousel"
id = "shelf"
"##;

fn file(text: &str) -> ThemeFile {
    ThemeFile::load(text).expect("a theme").0
}

#[test]
fn a_note_key_is_read_in_either_spelling_to_its_element_and_key() {
    let f = file(PLACES);
    let place = |key: &str| note_place(&f, key);
    let at = |p: ElPath| Some((ViewKind::Games, p));
    let key = |k: &str| Some(k.to_string());
    let info = ElPath::top(0);
    let year = info.child(super::super::ops::Nest::Children, 0);
    assert_eq!(place("[games] shelf.visible_items"), (at(ElPath::top(1)), key("visible_items")));
    assert_eq!(place("[games] info/year.style.color"), (at(year.clone()), key("style.color")));
    assert_eq!(place("[games] #0/#0.text"), (None, key("text")), "#0 is a part's place and an item's both");
    assert_eq!(place("[games] info/#1.text"), (at(info.child(super::super::ops::Nest::Children, 1)), key("text")));
    assert_eq!(place("[variants.Big.games] shelf.item_size"), (at(ElPath::top(1)), key("item_size")));
    assert_eq!(place("games.elements[0].children[0].text"), (at(year), key("text")));
    assert_eq!(place("games.elements[1]"), (at(ElPath::top(1)), None));
    assert_eq!(place("[desktop] window_radius"), (None, key("desktop.window_radius")));
    assert_eq!(place("[desktop.controls.play] padding"), (None, key("desktop.controls.play.padding")));
    assert_eq!(place("[desktop.views.tile]"), (None, key("desktop.views.tile")));
    assert_eq!(place("[desktop.views.topbar] t.style.color"), (None, key("desktop.views.topbar")));
    assert_eq!(place("[palette] zz-y"), (None, key("palette.zz-y")));
    assert_eq!(place("[games] background"), (None, key("games.background")));
    assert_eq!(place("theme.name"), (None, key("theme.name")));
    assert_eq!(place("color_schemes.nan.palette.big"), (None, key("color_schemes.nan.palette.big")));
    assert_eq!(place(""), (None, None), "the count of notes not listed is about the whole theme");
}

#[test]
fn the_check_page_says_which_element_and_key_each_note_is_about() {
    let text = format!(
        "{PLACES}visible_items = 999\nselected_border = \"@nope\"\nopacity = \"half\"\n\n\
         [desktop]\nbogus = 1\nrows = {{ zz = 1 }}\n\n[desktop.frame.sidebar]\nfill = \"#000000\"\n\n\
         [desktop.views.hologram]\n\n[theme]\nname = \"t\"\nbogus = 2\n"
    );
    let doc = super::super::doc::Doc::new("t".into(), "/nonexistent/check".into(), &text).expect("a theme");
    let found = check_doc(&doc);
    let about = |key: &str| found.iter().find(|f| f.key.as_deref() == Some(key));
    let shelf = Some((ViewKind::Games, ElPath::top(1)));
    for key in ["visible_items", "selected_border", "opacity"] {
        assert_eq!(about(key).map(|f| f.at.clone()), Some(shelf.clone()), "{key}: {found:#?}");
    }
    for key in ["desktop.bogus", "desktop.rows.zz", "desktop.frame.sidebar", "desktop.views.hologram", "theme.bogus"] {
        assert!(about(key).is_some_and(|f| f.at.is_none()), "{key}: {found:#?}");
    }
}

#[test]
fn no_built_in_has_a_section_key_lodestar_does_not_know() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/themes");
    for f in std::fs::read_dir(dir).expect("the built-ins").flatten() {
        let text = std::fs::read_to_string(f.path()).expect("a theme");
        let raw = crate::theme::load::read_table(&text).expect("a table");
        let mut unknown = vec![];
        unknown_section_keys(&raw, &mut unknown);
        assert_eq!(unknown, Vec::<String>::new(), "{:?}", f.path());
    }
}

#[test]
fn the_games_background_is_a_value_lodestar_knows() {
    let text = "[[games.elements]]\ntype = \"image\"\npath = [\"{game.backdrop}\", \"{art.cover}\"]\n";
    let found = check(&file(text), None);
    assert!(!found.iter().any(|f| f.text.contains("backdrop")), "{found:#?}");
    for wrong in [
        "type = \"image\"\npath = \"x{game.backdrop}\"",
        "type = \"image\"\npath = \"video:{game.backdrop}\"",
        "type = \"text\"\ntext = \"{game.backdrop}\"",
        "type = \"grid\"\nitem_image = \"{game.backdrop}\"",
        "type = \"image\"\npath = \"{art.cover}\"\nvisible_if = \"{game.backdrop}\"",
    ] {
        let found = check(&file(&format!("[[games.elements]]\n{wrong}\n")), None);
        assert!(found.iter().any(|f| f.text.contains("where it shows nothing")), "{wrong}: {found:#?}");
    }
}

#[test]
fn every_video_of_a_picture_missing_from_the_folder_is_named() {
    let dir = tempfile::tempdir().expect("a folder");
    std::fs::write(dir.path().join("hero.png"), b"x").expect("a file");
    let folder = ThemeFolder::open(dir.path().to_path_buf());
    let text = "[[games.elements]]\ntype = \"image\"\n\
                path = [\"video:{art.video}\", \"video:videos/intro.mp4\", \"video:videos/b.mp4\", \"hero.png\"]\n";
    let found: Vec<String> = check(&file(text), Some(&*folder)).into_iter().map(|f| f.text).collect();
    for name in ["videos/intro.mp4", "videos/b.mp4"] {
        assert!(found.iter().any(|t| t.contains(name)), "{name}: {found:#?}");
    }
    assert!(!found.iter().any(|t| t.contains("hero.png") || t.contains("art.video")), "{found:#?}");
}

#[test]
fn a_part_inside_a_box_or_a_scroll_box_is_checked_and_shown_where_it_is() {
    let dir = tempfile::tempdir().expect("a folder");
    let folder = ThemeFolder::open(dir.path().to_path_buf());
    for kind in ["box", "scroll"] {
        // A controller screen can't hold a box yet (loading one there sets it aside), but the
        // model can, and the desktop window's parts do.
        let mut f = file("[[games.elements]]\ntype = \"carousel\"\n");
        let part = format!("type = \"{kind}\"\nchildren = [{{ type = \"image\", path = \"missing.png\" }}]");
        f.games.elements.push(Element::from_table(toml::from_str(&part).expect("a table")));
        assert_eq!(f.games.elements[1].kind(), kind);
        let found = check(&f, Some(&*folder));
        let child = ElPath::top(1).child(super::super::ops::Nest::Children, 0);
        let missing = found.iter().find(|f| f.text.contains("missing.png")).unwrap_or_else(|| panic!("{found:#?}"));
        assert_eq!(missing.at, Some((ViewKind::Games, child)), "{kind}");
    }
}

#[test]
fn a_change_for_a_layer_that_names_what_the_palette_hasnt_got_or_holds_the_wrong_kind_is_named() {
    let text = "[palette]\nglass = \"#ffffff80\"\n\n[[games.elements]]\ntype = \"text\"\nid = \"t\"\ntext = \"x\"\n\n\
                [variants.v.games.t]\nstyle = { color = \"@missing\", font_size = \"big\" }\nopacity = \"@glass\"\n\n\
                [aspects.\"4:3\".games.t]\nstyle = { color = \"@glass\" }\n";
    let found = check(&file(text), None);
    let lines: Vec<&str> = found.iter().filter(|f| f.text.starts_with('[')).map(|f| f.text.as_str()).collect();
    let at = Some((ViewKind::Games, ElPath::top(0)));
    for (start, key) in [
        ("[variants.v.games] t.style.color names “@missing”", "style.color"),
        ("[variants.v.games] t.style.font_size can't be read", "style.font_size"),
        ("[variants.v.games] t.opacity names “@glass”, a colour in the theme's [palette]", "opacity"),
    ] {
        let f = found.iter().find(|f| f.text.starts_with(start)).unwrap_or_else(|| panic!("{start}: {lines:#?}"));
        assert_eq!((f.at.clone(), f.key.as_deref()), (at.clone(), Some(key)));
    }
    assert_eq!(lines.len(), 3, "the shape's change uses a colour the palette has: {lines:#?}");
    assert_eq!(
        check(&file("[[games.elements]]\ntype = \"text\"\n"), None).iter().filter(|f| f.text.starts_with('[')).count(),
        0
    );
}

#[test]
fn a_colour_scheme_with_a_value_the_palette_cant_take_is_named() {
    let text =
        "[color_schemes.x]\npalette = { accent = \"zz\" }\n\n[color_schemes.y]\npalette = { accent = \"#ff0000\" }\n";
    let found = check(&file(text), None);
    let schemes: Vec<&str> =
        found.iter().filter(|f| f.text.contains("colour scheme")).map(|f| f.text.as_str()).collect();
    assert_eq!(schemes.len(), 1, "{schemes:#?}");
    assert!(schemes[0].contains("“x”") && schemes[0].contains("accent"));
}

#[test]
fn a_box_size_that_names_a_palette_number_the_theme_hasnt_got_is_named() {
    let text = "[palette]\ngap = 12\n\n[[desktop.views.panel.elements]]\ntype = \"box\"\nid = \"b\"\nwidth = \"@gap\"\nheight = \"@nope\"\n";
    let found = check(&file(text), None);
    let sizes: Vec<&Finding> = found.iter().filter(|f| f.text.contains("names “@")).collect();
    assert_eq!(sizes.len(), 1, "{found:#?}");
    assert!(sizes[0].text.starts_with("[desktop.views.panel] b.height names “@nope”"), "{}", sizes[0].text);
    assert!(sizes[0].text.ends_with(": it is sized as if it weren't set."), "{}", sizes[0].text);
}

#[test]
fn the_notes_name_a_value_of_a_desktop_parts_text_that_couldnt_be_read() {
    let text = "[[desktop.views.topbar.elements]]\ntype = \"text\"\nid = \"t\"\ntext = \"x\"\nstyle = { color = 9 }\n";
    let (_, notes) = ThemeFile::load(text).expect("a theme");
    assert!(notes.iter().any(|n| n.key == "[desktop.views.topbar] t.style.color"), "{notes:#?}");
}

#[test]
fn a_line_past_the_cap_takes_the_place_of_the_least_severe_line_never_one_of_its_own_level() {
    let mut listed = Listed::default();
    for i in 0..NOTES - 1 {
        add(&mut listed, Level::Warning, format!("w{i}"));
    }
    add(&mut listed, Level::Note, "n".into());
    // The list is full: a problem takes the place of a line of the least severe level.
    add(&mut listed, Level::Problem, "p0".into());
    let [problems, warnings, notes] = listed.lines.each_ref().map(Vec::len);
    assert_eq!((problems, warnings, notes), (1, NOTES - 1, 0));
    for i in 1..=NOTES {
        add(&mut listed, Level::Problem, format!("p{i}"));
    }
    let (lines, more) = listed.into_lines();
    let texts: Vec<&str> = lines.iter().map(|f| f.text.as_str()).collect();
    // Once every line is a problem, a later one is only counted: the first ones stay.
    assert_eq!(texts, (0..NOTES).map(|i| format!("p{i}")).collect::<Vec<_>>());
    assert!(more.is_some_and(|f| f.text.starts_with("…and 1001 more notes")));
}

/// An element of each kind with a value Lodestar doesn't know in every text it holds, each
/// named after the key it is at.
const TYPOS: &[&str] = &[
    r#"type = "text"
text = "{game.name} {ui.text}"
visible_if = "{ui.visible_if}"
hidden_if = "{ui.hidden_if} == x"
active_if = "{ui.active_if}"
states = [{ set = {} }, { when = "{ui.states}", set = { opacity = 0.5 } }]
tooltip = "Play {ui.tooltip}"
width = "{ui.width}"
height = "{ui.height}""#,
    r#"type = "image"
path = ["video:{ui.path}", "{game.backdrop}"]
fallback_text = "{ui.fallback_text}""#,
    r#"type = "rect"
fill = "{ui.fill}""#,
    r#"type = "carousel"
item_image = ["{art.cover}", "{ui.item_image}"]
item_subtext = "{ui.item_subtext}"
item_caption = "{ui.item_caption}"
item_text = "{ui.item_text}""#,
    r#"type = "grid"
item_text = "{ui.item_text}"
tiles = { background_image = "{ui.tiles.background_image}", selector_image = "{ui.tiles.selector_image}" }"#,
    r#"type = "rows"
title = "{ui.title}"
item_text = "{ui.item_text}""#,
    r#"type = "textlist"
item_text = "{ui.item_text}"
selector_image = "{ui.selector_image}""#,
    r#"type = "rating"
value = "{ui.value}"
filled_path = "{ui.filled_path}"
unfilled_path = "{ui.unfilled_path}""#,
    r#"type = "datetime"
value = "{ui.value}""#,
    r#"type = "box"
layout = "grid"
row_sizes = ["{ui.row_sizes}", "*"]
column_sizes = [{ size = "{ui.column_sizes}", max = 100 }]
repeat = "{ui.repeat}"
order = "{ui.order}""#,
];

/// The words after `{ui.` in `text`, up to the brace.
fn typos(text: &str) -> Vec<&str> {
    text.split("{ui.").skip(1).filter_map(|rest| rest.split_once('}')).map(|(key, _)| key).collect()
}

#[test]
fn a_typo_in_any_text_of_an_element_has_one_line_which_goes_to_its_setting() {
    for toml in TYPOS {
        let e = Element::from_table(toml::from_str(toml).expect("a table"));
        let rows = super::super::fields::rows_for_kind(e.kind());
        let mut f = file("[[games.elements]]\ntype = \"carousel\"\n");
        f.games.elements.push(e);
        let lines = check(&f, None);
        let mut found = vec![];
        for line in lines.iter().filter(|f| f.text.ends_with("a typo?")) {
            assert_eq!((line.level, &line.at), (Level::Warning, &Some((ViewKind::Games, ElPath::top(1)))));
            let key = line.key.as_deref().expect("its key");
            assert_eq!(typos(&line.text), [key], "{line:?}");
            assert!(super::super::fields::row_at(&rows, key).is_some(), "{key} has a row");
            found.push(key);
        }
        let mut want = typos(toml);
        found.sort_unstable();
        want.sort_unstable();
        assert_eq!(found, want, "{toml}");
    }
}

#[test]
fn a_typo_line_names_its_setting_and_two_states_with_the_same_typo_have_one_line() {
    let states = |second: &str| {
        let theme = file(&format!(
            "[[games.elements]]\ntype = \"carousel\"\nstates = [{{ when = \"{{game.nmae}}\", set = {{ opacity = 0.5 }} }}, \
             {{ when = \"{{{second}}} == x\", set = {{ opacity = 1 }} }}]\n"
        ));
        check(&theme, None).into_iter().map(|f| f.text).filter(|t| t.ends_with("a typo?")).collect::<Vec<_>>()
    };
    let line = |k: &str| format!("a carousel (Games) uses {{{k}}} in “states”, which Lodestar doesn't know — a typo?");
    assert_eq!(states("game.nmae"), [line("game.nmae")]);
    assert_eq!(states("game.yaer"), [line("game.nmae"), line("game.yaer")]);
}

#[test]
fn the_same_typo_in_two_settings_has_a_line_for_each() {
    let theme = file(
        "[[games.elements]]\ntype = \"text\"\ntext = \"{game.nmae}\"\nvisible_if = \"{game.nmae}\"\n\
         tooltip = \"{game.nmae}\"\n",
    );
    let found = check(&theme, None).into_iter().filter(|f| f.text.ends_with("a typo?"));
    let mut keys: Vec<String> = found.map(|f| f.key.expect("its key")).collect();
    keys.sort();
    assert_eq!(keys, ["text", "tooltip", "visible_if"]);
}

#[test]
fn a_variable_on_a_controller_screen_is_no_typo_and_is_named_only_where_it_leaves_a_text_empty() {
    let lines = |keys: &str| -> Vec<(String, Option<String>)> {
        let theme = file(&format!("[[games.elements]]\ntype = \"text\"\n{keys}"));
        let found = check(&theme, None).into_iter().filter(|f| f.text.contains("{var."));
        found.map(|f| (f.text, f.key)).collect()
    };
    let inert = "active_if = \"{var.tab} == 1\"\ntooltip = \"Page {var.tab}\"\n\
                 states = [{ when = \"{self.active} && {var.more}\", set = { opacity = 0.5 } }]\n";
    assert_eq!(lines(inert), []);
    let empty = "a text (Games) uses {var.tab} in “text”, which is empty here: only a part of the desktop window has variables.";
    assert_eq!(lines("text = \"Page {var.tab}\""), [(empty.to_string(), Some("text".to_string()))]);
}

#[test]
fn a_typo_in_any_text_of_a_desktop_part_has_one_line_which_names_its_setting() {
    for toml in TYPOS {
        let mut f = file("[desktop.views.page]\nelements = [{ type = \"rect\" }]\n");
        f.desktop.views.get_mut(DeskPart::Page).expect("the part").elements[0] =
            Element::from_table(toml::from_str(toml).expect("a table"));
        let lines = check(&f, None);
        let mut found = vec![];
        for line in lines.iter().filter(|f| f.text.ends_with("A typo?")) {
            let key = typos(&line.text)[0];
            assert!(line.text.contains(&format!("“{key}” uses {{ui.{key}}}")), "{line:?}");
            found.push(key);
        }
        let mut want = typos(toml);
        found.sort_unstable();
        want.sort_unstable();
        assert_eq!(found, want, "{toml}");
    }
}

#[test]
fn no_built_in_holds_a_value_lodestar_does_not_know() {
    for (key, file) in crate::theme::builtin::all() {
        let typos: Vec<String> =
            check(&file, None).into_iter().map(|f| f.text).filter(|t| t.ends_with("typo?")).collect();
        assert_eq!(typos, Vec::<String>::new(), "{key}");
    }
}
