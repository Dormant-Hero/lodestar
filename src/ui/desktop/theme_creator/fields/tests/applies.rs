//! Which rows do something where an element sits.

use super::model::desktop_only;
use super::*;

const TOP: Place = Place { parent: Parent::Screen, desktop: false, base: true };

/// A kind's table with nothing set: its defaults.
fn defaults(kind: &str) -> toml::Table {
    let bare = toml::Table::from_iter([("type".to_string(), toml::Value::String(kind.into()))]);
    Element::from_table(bare).to_table().expect("a table")
}

fn verdict(kind: &str, path: &str, place: Place, set: &str) -> Verdict {
    let rows = rows_for_kind(kind);
    let row = rows.iter().find(|r| r.path == path).unwrap_or_else(|| panic!("{kind} has {path}"));
    row.verdict(place, &rows, &toml::from_str(set).expect("a table"), &defaults(kind))
}

#[test]
fn a_key_that_needs_another_keys_value_is_greyed_with_the_reason() {
    assert_eq!(
        verdict("carousel", "wheel_angle", TOP, "orientation = 'horizontal'"),
        Verdict::Greyed("Only used when Runs is “On a curve”, “Wheel, down” or “Wheel, across”".into())
    );
    // Unset is the default, which runs across.
    assert!(matches!(verdict("carousel", "wheel_angle", TOP, ""), Verdict::Greyed(_)));
    assert_eq!(verdict("carousel", "wheel_angle", TOP, "orientation = 'wheel'"), Verdict::Applies);
    assert_eq!(
        verdict("carousel", "selected_margins", TOP, "orientation = 'wheel'"),
        Verdict::Greyed("Not used when Runs is “On a curve”, “Wheel, down” or “Wheel, across”".into())
    );
    assert_eq!(verdict("rect", "track", TOP, ""), Verdict::Greyed("Only used when Filled by is set".into()));
    assert_eq!(verdict("rect", "track", TOP, "fill = '{game.achievementspercent}'"), Verdict::Applies);
    assert_eq!(
        verdict("datetime", "value", TOP, "clock = true"),
        Verdict::Greyed("Only used when Clock is “off”".into())
    );
}

#[test]
fn a_key_of_another_place_is_left_out_and_one_of_another_kind_has_no_row() {
    assert!(rows_for_kind("grid").iter().all(|r| r.path != "wheel_origin"));
    assert_eq!(verdict("carousel", "origin", TOP, ""), Verdict::Applies);
    let in_stack = Place { parent: Parent::Stack, ..TOP };
    assert_eq!(verdict("carousel", "origin", in_stack, ""), Verdict::Absent("the stack it sits in places it".into()));
    assert_eq!(verdict("carousel", "margin", in_stack, ""), Verdict::Applies);
    assert_eq!(
        verdict("carousel", "margin", TOP, ""),
        Verdict::Absent("takes effect when this sits in a stack".into())
    );
    let in_box = Place { parent: Parent::Box, desktop: true, base: true };
    for key in ["dock", "cell", "width", "height", "min", "max", "halign", "valign", "inherit_corners"] {
        assert_eq!(verdict("text", key, in_box, ""), Verdict::Applies, "{key}");
        assert_eq!(verdict("text", key, TOP, ""), Verdict::Absent("takes effect when this sits in a box".into()));
    }
    for key in ["action", "tooltip", "states", "active_if"] {
        assert_eq!(verdict("text", key, in_box, ""), Verdict::Applies);
        assert!(matches!(verdict("text", key, TOP, ""), Verdict::Absent(_)));
    }
}

#[test]
fn only_the_theme_itself_names_its_elements() {
    let layer = Place { base: false, ..TOP };
    for key in ["name", "id"] {
        assert_eq!(verdict("text", key, TOP, ""), Verdict::Applies);
        assert_eq!(verdict("text", key, layer, ""), Verdict::Greyed("only the theme itself names its elements".into()));
    }
    let theme: Vec<&Row> = sections::THEME.iter().collect();
    let read_only: Vec<&str> = theme
        .iter()
        .filter(|r| matches!(r.verdict(TOP, &theme, &toml::Table::new(), &toml::Table::new()), Verdict::Greyed(_)))
        .map(|r| r.path)
        .collect();
    assert_eq!(read_only, ["format", "id", "made_with"]);
}

/// How many rows each kind draws at the top of a screen, nothing set, with what each counts.
#[test]
fn each_kind_has_this_many_settings_on_a_screen() {
    let counts: Vec<(&str, usize)> = kinds::KINDS
        .iter()
        .map(|k| {
            let rows = rows_for_kind(k.key);
            let place = Place { desktop: desktop_only(k.key), ..TOP };
            let here = rows
                .iter()
                .filter(|r| {
                    !matches!(r.verdict(place, &rows, &toml::Table::new(), &defaults(k.key)), Verdict::Absent(_))
                })
                .count();
            (k.key, here)
        })
        .collect();
    println!("{counts:?}");
    assert_eq!(
        counts,
        [
            ("image", 31),
            ("text", 21),
            ("rect", 20),
            ("carousel", 47),
            ("grid", 39),
            ("textlist", 28),
            ("rating", 17),
            ("datetime", 20),
            ("rail", 21),
            ("rows", 42),
            ("badges", 21),
            ("stack", 25),
            ("helpbar", 23),
            ("box", 33),
            ("scroll", 33),
            ("slot", 18),
        ]
    );
}

#[test]
fn a_pictures_video_rows_are_greyed_until_it_plays_a_video() {
    for key in ["video_delay", "video_fade", "video_plays"] {
        assert_eq!(
            verdict("image", key, TOP, "path = 'x.png'"),
            Verdict::Greyed("Only used when Picture plays a video".into()),
            "{key}"
        );
        assert!(matches!(verdict("image", key, TOP, ""), Verdict::Greyed(_)), "{key}");
        assert_eq!(verdict("image", key, TOP, "path = ['video:{art.video}', 'x.png']"), Verdict::Applies, "{key}");
        assert_eq!(verdict("image", key, TOP, "path = '{game.backdrop}'"), Verdict::Applies, "{key}");
    }
}
