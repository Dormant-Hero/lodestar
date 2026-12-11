use super::super::super::ops::{Layer, keys};
use super::*;

const THEME: &str = r##"
[[games.elements]]
type = "text"
id = "t"
text = "{game.name}"
opacity = "half"
glowz = 3
overflow = "clip"
"##;

fn doc() -> Doc {
    Doc::new("t".into(), "/nonexistent/kept".into(), THEME).expect("a theme")
}

fn element(doc: &Doc) -> Element {
    doc.file.games.elements[0].clone()
}

#[test]
fn a_value_that_couldnt_be_read_and_a_key_without_a_setting_are_kept_and_said() {
    let doc = doc();
    let text = doc.text().expect("saves");
    assert!(text.contains("opacity = \"half\"") && text.contains("glowz = 3"), "{text}");
    let problems = problems(&doc, ViewKind::Games, &ElPath::top(0), &element(&doc));
    let opacity = problems.iter().find(|p| p.key == "opacity").expect("the opacity");
    assert_eq!(opacity.raw.as_deref(), Some("\"half\""));
    assert!(opacity.marked());
    let overflow = problems.iter().find(|p| p.key == "overflow").expect("a later version's value");
    assert!(!overflow.marked() && overflow.words.contains("drawn by a later version"), "{overflow:?}");
    let table = element(&doc).to_table().expect("a table");
    let rows: Vec<&str> = super::super::super::fields::rows_for_kind("text").iter().map(|r| r.path).collect();
    assert_eq!(kept(&table, &rows).into_iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["glowz"]);
}

#[test]
fn use_the_default_drops_the_kept_value_and_a_kept_key_is_changed_or_taken_out_in_the_theme_itself() {
    let mut doc = doc();
    let at = ElPath::top(0);
    doc.change("Use the default", |f| {
        keys::reset_key(f, &Layer::Base, ViewKind::Games, &at, "opacity").expect("taken back");
    });
    assert!(!doc.text().expect("saves").contains("half"));
    doc.change("Change a kept key", |f| {
        keys::set_key(f, &Layer::Base, ViewKind::Games, &at, "glowz", Some(Value::Integer(5))).expect("set");
    });
    assert!(doc.text().expect("saves").contains("glowz = 5"));
    let mut file = doc.file.clone();
    let shape = Layer::Aspect("4:3".into());
    assert!(keys::set_key(&mut file, &shape, ViewKind::Games, &at, "glowz", None).is_err(), "not in a layer");
    doc.change("Take out a kept key", |f| {
        keys::set_key(f, &Layer::Base, ViewKind::Games, &at, "glowz", None).expect("taken out");
    });
    assert!(!doc.text().expect("saves").contains("glowz"));
}

#[test]
fn a_reason_the_loader_gives_is_said_in_plain_words() {
    let doc = doc();
    let problems = problems(&doc, ViewKind::Games, &ElPath::top(0), &element(&doc));
    let opacity = problems.iter().find(|p| p.key == "opacity").expect("the opacity");
    assert_eq!(opacity.words, "“half” isn't a number");
    let said = [
        ("unknown field `zzkey`, expected one of `a`, `b`", "Lodestar has no key “zzkey” here"),
        ("invalid type: boolean `true`, expected a string", "true isn't text"),
        ("invalid type: sequence, expected u32", "a list isn't a number"),
        ("unknown variant `sideways`, expected one of `horizontal`", "“sideways” isn't one of the words it takes"),
        ("invalid type: string \"x\", expected enum Wish", "invalid type: string \"x\", expected enum Wish"),
        ("not a number", "not a number"),
    ];
    for (reason, words) in said {
        assert_eq!(plain_reason(reason), words);
    }
}

#[test]
fn twenty_thousand_kept_keys_draw_two_hundred_rows() {
    let mut text = String::from("type = 'text'\n");
    for i in 0..20_000 {
        text.push_str(&format!("k{i} = {i}\n"));
    }
    let e = Element::from_table(toml::from_str(&text).expect("a table"));
    let table = e.to_table().expect("a table");
    let rows: Vec<&str> = super::super::super::fields::rows_for_kind("text").iter().map(|r| r.path).collect();
    assert_eq!(kept(&table, &rows).len(), 20_000);
    let started = std::time::Instant::now();
    let place = super::super::super::fields::Place {
        parent: super::super::super::fields::Parent::Screen,
        desktop: false,
        base: true,
    };
    let drawn = super::super::controls::tests::draw(&e, &crate::theme::Palette::default(), place, true, false, vec![]);
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
    assert!(drawn.width <= 346.5, "kept rows keep to the panel: {}", drawn.width);
}

#[test]
fn a_value_that_couldnt_be_read_shows_what_is_used_in_its_rows_unit() {
    let doc = doc();
    let e = element(&doc);
    let problems = problems(&doc, ViewKind::Games, &ElPath::top(0), &e);
    let place = super::super::super::fields::Place {
        parent: super::super::super::fields::Parent::Screen,
        desktop: false,
        base: true,
    };
    let groups = std::collections::HashMap::new();
    let shows = super::super::row::Shows { everything: true, all: true, groups: &groups, found: None };
    let (_, texts) = super::super::controls::tests::frames(
        &e,
        &doc.file.palette,
        place,
        true,
        false,
        vec![vec![]],
        shows,
        &problems,
    );
    let said = texts.iter().find(|(t, _)| t.starts_with("The file says opacity")).expect("the opacity's line");
    assert!(said.0.contains("“half” isn't a number. 100 % is used"), "{}", said.0);
    let field = texts.iter().filter(|(t, _)| t == "100").count();
    assert_eq!(field, 1, "the field shows what is used, not 0");
}

#[test]
fn a_condition_that_cant_be_read_or_never_turns_around_is_marked_at_its_setting() {
    let theme = "[[games.elements]]\ntype = \"text\"\ntext = \"x\"\n\
                 visible_if = \"({game.installed} && {game.favorite}\"\nhidden_if = \"!{game.name} == Portal\"\n";
    let doc = Doc::new("t".into(), "/nonexistent/kept".into(), theme).expect("a theme");
    let said: Vec<(String, String, bool)> = problems(&doc, ViewKind::Games, &ElPath::top(0), &element(&doc))
        .into_iter()
        .map(|p| (p.key.clone(), p.words.clone(), p.marked()))
        .collect();
    let line = |key: &str, words: &str| (key.to_string(), words.to_string(), true);
    assert_eq!(
        said,
        [
            line("visible_if", "Lodestar can't read this condition, so it never shows: a bracket isn't closed."),
            line(
                "hidden_if",
                "In “!{game.name} == Portal”, the “!” is read as text, not as “not”. To turn the test around, write “{game.name} != Portal”."
            ),
        ]
    );
}
