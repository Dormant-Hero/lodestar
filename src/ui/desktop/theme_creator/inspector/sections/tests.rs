use super::super::super::fields::{KINDS, Parent, Place, row_at, rows_for_file, rows_for_kind};
use super::super::controls::tests::{draw, probe};
use super::super::row::Shows;
use super::*;
use crate::theme::Element;
use std::collections::HashMap;

const THEME: &str = r##"
[theme]
name = "Probe"

[palette]
glass = "#20304080"

[desktop.controls.button]
height = 30

[desktop.views.topbar]
elements = []
"##;

fn doc() -> Doc {
    Doc::new("t".into(), "/nonexistent/sections".into(), THEME).expect("a theme")
}

/// The keys the open section `path` draws with a control that can change them.
fn drawn(doc: &Doc, path: &str) -> Vec<String> {
    draw_section(doc, path).0
}

/// The open section `path` with every table unfolded: the keys it draws with a control that
/// can change them, and every text it paints.
fn draw_section(doc: &Doc, path: &str) -> (Vec<String>, Vec<String>) {
    let open = open_at(path).expect("a section");
    let file = table_of(&doc.file);
    let empty = Table::new();
    let shown = table_at(&file, &open.at).unwrap_or(&empty).clone();
    let base = table_at(defaults(), &open.at).unwrap_or(&empty).clone();
    let ctx = egui::Context::default();
    let palette = doc.file.palette.clone();
    let pal = Pal::from_palette(&palette);
    let (fonts, groups) = (vec!["regular".to_string()], HashMap::new());
    let (mut bind, mut pick) = (None, None);
    let mut keys = vec![];
    let mut out = ctx.run_ui(Default::default(), |ui| {
        let mut p = Panel {
            pal: &pal,
            palette: &palette,
            body_text: 14.0,
            fonts: &fonts,
            value: &|_| String::new(),
            condition: None,
            view: crate::theme::ViewKind::Games,
            base: units::Base::new(Parent::Screen, open.at.starts_with("desktop"), 16.0 / 9.0),
            reading: units::Reading::Pixels,
            bind: &mut bind,
            pick: &mut pick,
            picked: None,
            salt: Id::unique("sections"),
            top: false,
            unfold: true,
            edits: vec![],
            files: vec![],
            select: None,
            drawn: vec![],
            shows: Shows { everything: true, all: true, groups: &groups, found: None },
            toggled: None,
            held: vec![],
            marks: None,
            problems: &[],
            flash: None,
            reveal: None,
            revealed: false,
            reset: None,
            jump: None,
            drill: None,
            gutter_unlinks: false,
        };
        row::section(ui, &mut p, &open.title, open.rows, &shown, &base);
        keys = p.drawn;
    });
    out.textures_delta.clear();
    let texts = out
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    (keys, texts)
}

/// A key at or under `key` that `rows` describe and values for it the model reads, other than
/// what `t` holds there: the key itself, or the first one inside its table that takes a value.
fn leaf(rows: &[&'static Row], key: &str, t: &Table) -> Option<(String, Vec<Value>)> {
    let row = row_at(rows, key)?;
    let now = layers::value_at(t, key);
    let empty = |v: &Value| v.as_array().is_some_and(Vec::is_empty) || v.as_table().is_some_and(Table::is_empty);
    let values: Vec<Value> = probe(row, key, now).into_iter().filter(|v| !empty(v)).collect();
    if !values.is_empty() {
        return Some((key.to_string(), values));
    }
    let last = key.rsplit('.').next().unwrap_or(key);
    match row.widget {
        Widget::List(entry) => {
            let item = probe(&Row { widget: *entry, ..*row }, key, None).into_iter().next().or_else(|| {
                entry.table()?.iter().find_map(|s| {
                    let v = probe(s, s.path, None).into_iter().next()?;
                    Some(Value::Table(Table::from_iter([(s.path.to_string(), v)])))
                })
            })?;
            Some((key.to_string(), vec![Value::Array(vec![item])]))
        }
        Widget::Map(entry) if last == "probe" => {
            Some((key.to_string(), probe(&Row { widget: *entry, ..*row }, key, None))).filter(|(_, v)| !v.is_empty())
        }
        Widget::Map(entry) if row.path == last => match entry.table() {
            Some(sub) => sub.iter().find_map(|s| leaf(rows, &format!("{key}.probe.{}", s.path), t)),
            None => leaf(rows, &format!("{key}.probe"), t),
        },
        w => w.table()?.iter().find_map(|s| leaf(rows, &format!("{key}.{}", s.path), t)),
    }
}

#[test]
fn every_setting_of_the_theme_own_that_was_only_in_the_file_is_changed_through_the_panel() {
    let doc = doc();
    let file_rows: Vec<&'static Row> = rows_for_file().iter().collect();
    let theme = drawn(&doc, "theme");
    for key in ["origin", "controller_mode"] {
        assert!(theme.contains(&key.to_string()), "theme.{key} has no row: {theme:?}");
    }
    assert!(drawn(&doc, "palette").contains(&"glass".to_string()), "a palette name of the theme's own");
    let desktop = drawn(&doc, "desktop");
    let mut n = 3;
    for row in open_at("desktop").expect("the desktop window").rows {
        let entries = matches!(row.widget, Widget::Map(_));
        assert!(entries || desktop.contains(&row.path.to_string()), "desktop.{} has no row", row.path);
        n += 1;
    }
    assert!(drawn(&doc, "desktop.controls.button").contains(&"height".to_string()), "a control's look opens");
    assert!(desktop.contains(&"views.topbar".to_string()), "a desktop part is its TOML");
    assert_eq!(n, 40);
    let keys = ["theme.origin", "theme.controller_mode", "palette.glass"]
        .into_iter()
        .map(str::to_string)
        .chain(open_at("desktop").expect("the desktop window").rows.iter().map(|r| format!("desktop.{}", r.path)));
    for key in keys {
        let mut file = doc.file.clone();
        let before = table_of(&file);
        let (at, values) = leaf(&file_rows, &key, &before).unwrap_or_else(|| panic!("{key}: nothing to set"));
        let changes = values.iter().any(|v| {
            let mut file = file.clone();
            keys::set_section_key(&mut file, &at, Some(v.clone())).is_ok()
                && layers::value_at(&table_of(&file), &at) != layers::value_at(&before, &at)
        });
        assert!(changes, "{at}: none of {values:?} changes it");
        file = doc.file.clone();
    }
}

#[test]
fn every_element_setting_that_was_only_in_the_file_has_a_row_that_changes_it() {
    let keys: &[(&str, &[&str])] = &[
        ("text", &["style.based_on", "transitions.appear.replay"]),
        ("carousel", &["id", "rotation_origin", "selected_radius", "selected_glow", "uninstalled_scrim"]),
        ("grid", &["caption_background", "tiles"]),
        ("text", &["dock", "cell", "width", "height", "min", "max", "halign", "valign", "inherit_corners"]),
        ("image", &["fallback_style", "shadow"]),
        ("rect", &["shadow"]),
        ("carousel", &["wheel_origin", "wheel_align", "cross_offset", "items_around", "item_tint", "selected_margins"]),
        ("textlist", &["selector_offset", "selected_background", "selected_background_margins"]),
        ("rows", &["item_text", "item_text_style"]),
        ("badges", &["column", "lines", "badge_gap", "icons"]),
        ("stack", &["border_color", "border_width", "max_width", "shadow"]),
        ("helpbar", &["entry_spacing", "label_spacing", "button_scale", "glyphs"]),
        ("slot", &["slot"]),
        (
            "box",
            &[
                "layout",
                "row_sizes",
                "column_sizes",
                "direction",
                "gap",
                "background",
                "border_color",
                "border_width",
                "shadow",
                "clip",
                "repeat",
                "order",
                "modal",
            ],
        ),
    ];
    let mut n = 0;
    for (kind, keys) in keys {
        let set = match (*kind, keys[0]) {
            ("carousel", _) => "orientation = 'wheel'",
            (_, "style.based_on") => "style = { font_size = 0.03 }",
            _ => "",
        };
        let e = Element::from_table(toml::from_str(&format!("type = '{kind}'\n{set}")).expect("a table"));
        let in_box = keys.contains(&"dock");
        let place = Place { parent: if in_box { Parent::Box } else { Parent::Screen }, desktop: false, base: true };
        let palette = crate::theme::Palette::default();
        let drawn = draw(&e, &palette, place, !in_box, true, vec![]).keys;
        let rows = rows_for_kind(kind);
        for key in *keys {
            assert!(drawn.iter().any(|k| k == key), "{kind}: {key} isn't drawn");
            let before = e.to_table().expect("a table");
            let (at, values) = leaf(&rows, key, &before).unwrap_or_else(|| panic!("{kind}: {key}: nothing to set"));
            let changes = values.iter().any(|v| {
                let mut changed = e.clone();
                keys::put_in(&mut changed, &at, Some(v.clone()));
                let after = changed.to_table().expect("a table");
                layers::value_at(&after, &at) != layers::value_at(&before, &at)
            });
            assert!(changes, "{kind}: {at}: none of {values:?} changes it");
            n += 1;
        }
    }
    assert!(KINDS.iter().all(|k| !k.key.is_empty()));
    assert_eq!(n, 58, "with action and tooltip, which the desktop parts' TOML takes, the element keys are 60");
    let mut file = doc().file;
    let part = toml::from_str::<Table>(
        "v = { elements = [{ type = 'text', text = 'x', action = 'play', tooltip = 'Play it' }] }",
    )
    .expect("a part")["v"]
        .clone();
    keys::set_section_key(&mut file, "desktop.views.topbar", Some(part)).expect("the part takes it");
    let text = file.to_theme_toml(None).expect("saves");
    assert!(text.contains("action = \"play\"") && text.contains("tooltip = \"Play it\""), "{text}");
}

#[test]
fn the_panel_never_changes_what_lodestar_writes_into_the_theme_itself() {
    let doc = doc();
    let theme = drawn(&doc, "theme");
    for key in ["id", "format", "made_with"] {
        assert!(!theme.contains(&key.to_string()), "theme.{key} is drawn to be changed");
        let mut file = doc.file.clone();
        assert!(keys::set_section_key(&mut file, &format!("theme.{key}"), Some(Value::String("x".into()))).is_err());
    }
}

#[test]
fn a_key_of_the_theme_own_opens_the_section_that_shows_it() {
    let at = |key: &str| section_of(key).expect("a section");
    assert_eq!(at("desktop.window_radius"), ("desktop".into(), "window_radius".into()));
    assert_eq!(at("desktop.controls.play.fill"), ("desktop.controls.play".into(), "fill".into()));
    assert_eq!(at("desktop.rows.zz"), ("desktop".into(), "rows.zz".into()));
    assert_eq!(at("theme.bogus"), ("theme".into(), "bogus".into()));
    assert_eq!(at("sounds"), ("sounds".into(), "sounds".into()));
    assert_eq!(at("color_schemes.night.label"), ("color_schemes.night".into(), "label".into()));
}

#[test]
fn ten_thousand_palette_names_draw_two_hundred_rows() {
    let mut text = String::from("[palette]\n");
    for i in 0..10_000 {
        text.push_str(&format!("n{i} = \"#102030\"\n"));
    }
    let doc = Doc::new("t".into(), "/nonexistent/sections".into(), &text).expect("a theme");
    let started = std::time::Instant::now();
    let names = drawn(&doc, "palette").into_iter().filter(|k| k.starts_with('n')).count();
    assert_eq!(names, super::super::kept::SHOWN);
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
}

#[test]
fn a_control_of_the_desktop_window_goes_back_to_the_window_and_a_section_left_alone_counts_none() {
    assert!(open_at("desktop.controls").is_none(), "the list of controls is a row of the window");
    assert_eq!(open_at("desktop.controls.button").map(|o| o.at), Some("desktop.controls.button".to_string()));
    let doc = doc();
    assert!(table_of(&ThemeFile::default()).get("desktop").is_none_or(Value::is_table));
    assert!(drawn(&doc, "desktop").iter().any(|k| k == "window_radius"));
}

#[test]
fn the_desktop_windows_settings_say_where_they_show() {
    for at in ["desktop", "desktop.controls.button", "desktop.rows"] {
        let words = shown_where(at, Some("Lodestar Ambient")).expect("said");
        assert!(words.contains("“Lodestar Ambient”") && words.contains("Settings ▸ Appearance"), "{words}");
        let words = shown_where(at, None).expect("said");
        assert!(words.contains("the desktop window behind this one") && words.contains("saved"), "{words}");
    }
    assert_eq!(shown_where("palette", Some("Lodestar Ambient")), None);
    assert_eq!(shown_where("desktop_extra", None), None);
}

#[test]
fn unset_text_sizes_show_the_sizes_the_window_uses() {
    let (_, texts) = draw_section(&doc(), "desktop");
    let at = texts.iter().position(|t| t == "Text sizes").expect("the text sizes");
    let shown = |label: &str| texts[at..].iter().skip_while(|t| *t != label).nth(1).cloned().unwrap_or_default();
    let sizes = ["Normal", "Small", "Large", "Larger", "Largest"].map(shown);
    assert_eq!(sizes, ["1.000", "0.82143", "1.07143", "1.42857", "1.85714"]);
}

#[test]
fn an_unset_share_shows_what_it_stands_for_in_its_unit() {
    let (_, texts) = draw_section(&doc(), "desktop");
    let after: Vec<&str> =
        texts.iter().skip_while(|t| *t != "Page art fade").skip(1).take(3).map(String::as_str).collect();
    assert_eq!(after.first(), Some(&"65"), "{after:?}");
    assert!(after.contains(&"%"), "{after:?}");
}

#[test]
fn an_empty_list_of_the_desktop_window_says_what_it_takes() {
    let (_, texts) = draw_section(&doc(), "desktop");
    for label in ["Art fades", "Over the art"] {
        let after = texts.iter().skip_while(|t| *t != label).nth(1).map(String::as_str);
        assert_eq!(after, Some("none: a TOML list, [ … ]"), "{label}");
    }
}

#[test]
fn the_list_counts_only_what_the_theme_sets_in_the_desktop_window() {
    let count = |doc: &Doc| {
        let open = open_at("desktop").expect("the desktop window");
        summary(&table_of(&doc.file), None, &open).expect("a count")
    };
    let built_ins = super::super::controls::tests::built_ins();
    let built_in = |name: &str| &built_ins.iter().find(|(n, _)| n == name).expect("a built-in").1;
    assert_eq!(count(built_in("lodestar.toml")), "0 set");
    assert_eq!(count(built_in("lodestar-ambient.toml")), "3 set");
    let one = Doc::new("t".into(), "/nonexistent/sections".into(), "[desktop.controls.button]\nheight = 30\n")
        .expect("a theme");
    assert_eq!(count(&one), "1 set");
}

#[test]
fn the_windows_corners_are_listed_with_the_windows_own_and_say_they_arent_drawn_yet() {
    let doc = Doc::new("t".into(), "/nonexistent/sections".into(), "[desktop.frame.inset]\ncorner_radius = 12.0\n")
        .expect("a theme");
    let (keys, texts) = draw_section(&doc, "desktop");
    let at = |label: &str| texts.iter().position(|t| t == label).unwrap_or_else(|| panic!("{label}: {texts:?}"));
    assert!(at("Window corners") < at("Control corners") && at("Control corners") < at("Look"), "{texts:?}");
    assert!(keys.contains(&"frame.inset.corner_radius".to_string()), "changed there: {keys:?}");
    let said: Vec<usize> =
        texts.iter().enumerate().filter(|(_, t)| t.contains("doesn't draw")).map(|(i, _)| i).collect();
    assert!(said.iter().any(|&i| i > at("Window corners") && i < at("Control corners")), "{texts:?}");
    assert!(said.iter().any(|&i| i > at("Frame")), "{texts:?}");

    let open = open_at("desktop").expect("the desktop window");
    let file = table_of(&doc.file);
    let found = search::in_section(
        &search::Query::new("window corners").expect("words"),
        open.rows,
        &file["desktop"].as_table().expect("a table").clone(),
    );
    assert_eq!(found.first().map(|f| f.path.as_str()), Some("frame.inset.corner_radius"));
    let mut changed = doc.file.clone();
    keys::set_section_key(&mut changed, "desktop.frame.inset.corner_radius", Some(Value::Float(16.0))).expect("set");
    assert_eq!(layers::value_at(&table_of(&changed), "desktop.frame.inset.corner_radius"), Some(&Value::Float(16.0)));
}

#[test]
fn an_unset_choice_says_it_is_not_set() {
    let (_, texts) = draw_section(&doc(), "desktop");
    let at = texts.iter().position(|t| t == "Window picture").expect("the window picture");
    let fit = texts[at..].iter().skip_while(|t| *t != "Fit").nth(1).map(String::as_str);
    assert_eq!(fit, Some("Not set"), "{:?}", &texts[at..]);
    assert!(!texts.iter().any(|t| t.trim_end() == "Custom:"), "{texts:?}");
}
