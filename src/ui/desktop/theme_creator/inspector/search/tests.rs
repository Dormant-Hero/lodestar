use super::*;
use crate::theme::Element;
use fields::Parent;

const TOP: Place = Place { parent: Parent::Screen, desktop: false, base: true };

fn find(kind: &str, set: &str, text: &str) -> Vec<Found> {
    let set: Table = toml::from_str(&format!("type = '{kind}'\n{set}")).expect("a table");
    let defaults = Element::from_table(Table::from_iter([("type".into(), Value::String(kind.into()))]))
        .to_table()
        .expect("a table");
    let kind = KINDS.iter().find(|k| k.key == kind).expect("a kind");
    let place = Place { desktop: kind.key == "box", ..TOP };
    in_element(&Query::new(text).expect("words"), kind, place, &set, &defaults)
}

fn paths(found: &[Found]) -> Vec<&str> {
    found.iter().map(|f| f.path.as_str()).collect()
}

#[test]
fn a_setting_is_found_by_its_label_key_help_group_choices_or_value() {
    let by_label = find("carousel", "", "items shown");
    assert_eq!(paths(&by_label), ["visible_items", "items_around"], "the wheel's count names it in its help");
    assert_eq!(by_label[0].under, Under::Nothing);

    let by_key = find("carousel", "", "item_text_style.font_size");
    assert_eq!(paths(&by_key), ["item_text_style.font_size"]);
    assert_eq!(by_key[0].under, Under::Key, "the label doesn't say why it was found");

    assert!(paths(&find("text", "", "rounds")).contains(&"corner_radius"), "its help says what it does");
    assert!(paths(&find("text", "", "motion")).contains(&"transitions.appear"), "its group");
    assert_eq!(paths(&find("carousel", "", "wheel down")), ["orientation"], "a word of its choices");
    let by_value = find("carousel", "selected_border = '#69a2ff'", "#69A2FF");
    assert_eq!(paths(&by_value), ["selected_border"], "the value it holds");
    assert!(find("carousel", "", "nothing has this word").is_empty());
}

#[test]
fn a_palette_name_finds_every_setting_that_follows_it() {
    let set = "item_background = '@accent'\nselected_border = '@accent/80'\n\
               item_text_style = { color = '@accent', font_size = 0.03 }\nitem_tint = '@text'";
    let found = find("carousel", set, "@accent");
    assert_eq!(paths(&found), ["item_text_style.color", "selected_border", "item_background"]);
    // A box keeps a palette name in its size as a word; the name finds it all the same.
    assert_eq!(paths(&find("box", "width = '@gap'", "@gap")), ["width"]);
}

#[test]
fn a_key_the_element_doesnt_use_is_found_with_the_reason() {
    let found = find("carousel", "", "blur");
    let blur = found.iter().find(|f| f.path == "blur").expect("found");
    assert_eq!(blur.dim.as_deref(), Some("A carousel doesn't use this"));
    let margin = find("carousel", "", "room around");
    assert_eq!(margin[0].dim.as_deref(), Some("takes effect when this sits in a stack"));
    let image = find("image", "", "wheel angle");
    assert_eq!(image[0].dim.as_deref(), Some("A picture doesn't use this"));
}

#[test]
fn the_theme_own_settings_are_counted_apart() {
    let file: Table = toml::from_str(
        "[theme]\nname = 'Night'\n[desktop]\ntile_fill = '@frost'\ncard_fill = '@frost'\n\
         [desktop.controls.button]\nnormal = { fill = '@frost' }\n[desktop.controls.field]\nheight = 30",
    )
    .expect("a table");
    let count = |text: &str| in_sections(&Query::new(text).expect("words"), &file);
    assert_eq!(count("@frost"), 3);
    assert_eq!(count("window corners"), 3, "the window's, the frame's inset it is, and menus' that say they aren't");
    assert_eq!(count("night"), 1);
    assert_eq!(count("nothing has this word"), 0);
}

#[test]
fn the_game_names_under_the_covers_lead_to_the_row_of_each_screen_and_say_which() {
    let q = Query::new("names under the covers").expect("words");
    let file: Vec<&Row> = fields::rows_for_file().iter().collect();
    let desktop = fields::row_at(&file, "desktop").and_then(|r| r.widget.table()).expect("the desktop window");
    assert_eq!(
        paths(&in_section(&q, desktop, &Table::new())),
        ["cover_title", "font_scale"],
        "and why their size stays"
    );
    let row = fields::row_at(&file, "desktop.cover_title").expect("a row");
    assert!(row.help.contains("desktop window") && row.help.contains("controller screens"), "{}", row.help);
    for kind in ["carousel", "grid", "rows"] {
        let found = find(kind, "", "names under the covers");
        assert!(paths(&found).contains(&"item_text"), "{kind}: {:?}", paths(&found));
        let help = fields::rows_for_kind(kind).into_iter().find(|r| r.path == "item_text").expect("a row").help;
        assert!(help.contains("controller screen") && help.contains("Desktop window ▸ Game names"), "{help}");
    }
}
