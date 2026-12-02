//! Switching a key between its short and long form.

use super::*;
use toml::Value;

fn widget(kind: &str, key: &str) -> Widget {
    row_at(&rows_for_kind(kind), key).expect("a row").widget
}

fn read(text: &str) -> Value {
    toml::from_str::<toml::Table>(&format!("v = {text}")).expect("a value")["v"].clone()
}

#[test]
fn switching_up_fills_every_part_from_the_short_form() {
    let up = |kind, key, now: &str| widget(kind, key).switch(&read(now)).expect("a switch");
    let corners = up("rect", "corner_radius", "0.01");
    assert_eq!(
        (corners.words, corners.to, corners.asks),
        ("Change to four corners", read("[0.01, 0.01, 0.01, 0.01]"), None)
    );
    let fill = up("rect", "color", "'@accent'");
    assert_eq!(fill.words, "Change to a gradient");
    assert_eq!(fill.to, read("{ stops = [['@accent', 0.0], ['@accent', 1.0]] }"), "the gradient keeps the link");
    assert_eq!(up("text", "style", "'title'").to, read("{ based_on = 'title' }"));
    assert_eq!(up("text", "style", "'title'").words, "Change to a style of its own");
}

#[test]
fn switching_down_asks_when_it_would_lose_something() {
    let down = |kind, key, now: &str| widget(kind, key).switch(&read(now)).expect("a switch");
    let same = down("rect", "corner_radius", "[0.02, 0.02, 0.02, 0.02]");
    assert_eq!((same.words, same.to, same.asks), ("Change back to one number", read("0.02"), None));
    let differ = down("rect", "corner_radius", "[1.2, 1.2, 0, 0]");
    assert_eq!(differ.to, read("1.2"));
    assert_eq!(differ.asks.as_deref(), Some("These four are not the same. Keeping the top-left, 1.2. Switch anyway?"));
    let two = down("rect", "color", "{ stops = [['#ff0000', 0.0], ['#0000ff', 1.0]] }");
    assert_eq!((two.to.clone(), two.asks.is_some()), (read("'#ff0000'"), true));
    assert!(down("rect", "color", "{ stops = [['@accent', 0.0], ['@accent', 1.0]] }").asks.is_none());
    let style = down("text", "style", "{ based_on = 'title', font_size = 0.03 }");
    assert_eq!((style.to, style.asks.is_some()), (read("'title'"), true));
    assert!(down("text", "style", "{ based_on = 'title' }").asks.is_none());
}

#[test]
fn four_equal_values_are_saved_as_one_and_the_row_is_short_again() {
    let mut e = Element::from_table(toml::from_str("type = 'rect'\ncorner_radius = 0.01").expect("a table"));
    crate::ui::desktop::theme_creator::ops::keys::put_in(
        &mut e,
        "corner_radius",
        Some(read("[0.03, 0.03, 0.03, 0.03]")),
    );
    let written = e.to_table().expect("a table");
    assert_eq!(written.get("corner_radius"), Some(&read("0.03")), "the writer's shortest form");
    let switch = widget("rect", "corner_radius").switch(&written["corner_radius"]).expect("a switch");
    assert_eq!(switch.words, "Change to four corners", "so the row offers the long form again");
}
#[test]
fn a_text_with_a_named_style_takes_one_of_its_style_keys() {
    let mut e = Element::from_table(toml::from_str("type = 'text'\nstyle = 'title'").expect("a table"));
    crate::ui::desktop::theme_creator::ops::keys::put_in(&mut e, "style.font_size", Some(read("0.04")));
    assert_eq!(e.to_table().expect("a table")["style"], read("{ based_on = 'title', font_size = 0.04 }"));
}
