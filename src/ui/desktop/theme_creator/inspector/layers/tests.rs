use super::*;

const THEME: &str = r##"
[palette]
accent = "#4c8dff"

[color_schemes.night]
label = "Night"
palette = { accent = "#ff8800" }

[[games.elements]]
type = "text"
id = "title"
text = "{game.name}"
style = { font_size = 0.021, color = "@accent" }

[[games.elements]]
type = "stack"
id = "info"

[[games.elements.children]]
type = "text"
id = "year"
text = "{game.year}"
max_lines = 2

[aspects."4:3".games.title]
style = { font_size = 0.019 }

[[aspects."4:3".games.info.children]]
type = "text"
id = "year"
text = "{game.year}"
max_lines = 3
"##;

fn doc(text: &str) -> Doc {
    Doc::new("t".into(), "/nonexistent/c0-layers".into(), text).expect("a theme")
}

fn four_three(scheme: Option<&str>) -> Shown {
    Shown { aspect: Some("4:3".into()), scheme: scheme.map(str::to_string), ..Default::default() }
}

fn float(v: f64) -> Value {
    Value::Float(v)
}

fn text(s: &str) -> Value {
    Value::String(s.into())
}

#[test]
fn a_value_comes_from_the_last_layer_that_sets_it_in_the_order_they_are_laid() {
    let doc = doc(THEME);
    let t = Tables::new(&doc.file, ViewKind::Games, &ElPath::top(0), &Layer::Base, &four_three(Some("night")))
        .expect("the title");
    let shape = || Source::Aspect("4:3".into());
    assert_eq!(t.sources("style.font_size"), [(Source::Base, float(0.021)), (shape(), float(0.019))]);
    assert_eq!(
        t.sources("style.color"),
        [(Source::Base, text("@accent")), (Source::Scheme("night".into()), text("#ff8800"))],
        "the scheme gives the palette entry the colour names"
    );
    assert!(t.sources("max_lines").is_empty(), "nothing sets it: its default is drawn");
    assert_eq!(value_at(&t.shown, "style.font_size"), Some(&float(0.021)), "the theme itself is being edited");
    assert_eq!(value_at(&t.defaults, "overflow"), Some(&text("ellipsis")));

    let plain = Tables::new(&doc.file, ViewKind::Games, &ElPath::top(0), &Layer::Base, &Shown::default()).unwrap();
    assert_eq!(plain.sources("style.font_size"), [(Source::Base, float(0.021))], "no shape shown");

    let in_shape =
        Tables::new(&doc.file, ViewKind::Games, &ElPath::top(0), &Layer::Aspect("4:3".into()), &Shown::default())
            .unwrap();
    assert_eq!(in_shape.sources("style.font_size").last(), Some(&(shape(), float(0.019))), "the layer being edited");
    assert_eq!(value_at(&in_shape.shown, "style.font_size"), Some(&float(0.019)));
}

#[test]
fn a_part_inside_another_takes_only_what_a_patch_changes_in_it() {
    let doc = doc(THEME);
    let year = ElPath::top(1).child(Nest::Children, 0);
    let t = Tables::new(&doc.file, ViewKind::Games, &year, &Layer::Base, &four_three(None)).expect("the year");
    assert_eq!(
        t.sources("max_lines"),
        [(Source::Base, Value::Integer(2)), (Source::Aspect("4:3".into()), Value::Integer(3))]
    );
    assert_eq!(t.sources("text"), [(Source::Base, text("{game.year}"))], "the patch repeats it unchanged");
}

#[test]
fn nothing_is_worked_out_again_while_nothing_changes() {
    let mut doc = doc(THEME);
    let mut memory = Memory::default();
    let shown = four_three(Some("night"));
    let at = ElPath::top(0);
    let first = memory.tables(&doc, ViewKind::Games, &at, &Layer::Base, &shown).expect("the title");
    let again = memory.tables(&doc, ViewKind::Games, &at, &Layer::Base, &shown).expect("the title");
    assert!(Arc::ptr_eq(&first, &again), "a second pass with nothing changed builds no table");

    doc.change("Bigger", |f| f.games.elements[0].common_mut().z = 4.0);
    let changed = memory.tables(&doc, ViewKind::Games, &at, &Layer::Base, &shown).expect("the title");
    assert!(!Arc::ptr_eq(&first, &changed), "a change to the theme is a new state");
    let other_layer = memory.tables(&doc, ViewKind::Games, &at, &Layer::Aspect("4:3".into()), &shown).unwrap();
    assert!(!Arc::ptr_eq(&changed, &other_layer), "so is another layer");
}

#[test]
fn another_theme_at_the_same_revision_is_not_taken_for_the_first() {
    let first = doc(THEME);
    let second = doc(&THEME.replace("font_size = 0.021", "font_size = 0.03"));
    assert_eq!((first.rev, second.rev), (1, 1));
    let mut memory = Memory::default();
    let at = ElPath::top(0);
    let size = |t: &Tables| value_at(&t.shown, "style.font_size").cloned();
    let a = memory.tables(&first, ViewKind::Games, &at, &Layer::Base, &Shown::default()).unwrap();
    let b = memory.tables(&second, ViewKind::Games, &at, &Layer::Base, &Shown::default()).unwrap();
    assert_eq!((size(&a), size(&b)), (Some(float(0.021)), Some(float(0.03))));
}

const CONSOLES: &str = r##"
[[games.elements]]
type = "text"
id = "title"
text = "{game.name}"
style = { font_size = 0.021 }

[overrides."platform:snes".games.title]
style = { font_size = 0.03 }
"##;

#[test]
fn each_state_of_a_row_has_its_own_reset() {
    let doc = doc(THEME);
    let title = ElPath::top(0);
    let tables = |layer: &Layer, shown: &Shown| {
        Tables::new(&doc.file, ViewKind::Games, &title, layer, shown).expect("the title")
    };
    let shape = Source::Aspect("4:3".into());
    let base_only = tables(&Layer::Base, &Shown::default());
    let size = base_only.sources("style.font_size");
    let default = float(0.03);
    assert_eq!(
        reset(&size, &Source::Base, Some(&default)),
        Reset::Default { to: Some(default.clone()) },
        "the theme sets it"
    );
    assert_eq!(mark(&size, &Source::Base), Mark::Plain, "nothing marks the theme's own values");
    let in_shape = tables(&Layer::Aspect("4:3".into()), &Shown::default()).sources("style.font_size");
    assert_eq!(
        reset(&in_shape, &shape, Some(&default)),
        Reset::TakeOut { gone: float(0.019), then: Some(float(0.021)) },
        "the layer being edited sets it: taking it out shows the theme's own value"
    );
    assert_eq!(mark(&in_shape, &shape), Mark::Here);
    let max_lines = tables(&Layer::Aspect("4:3".into()), &Shown::default()).sources("text");
    assert_eq!(reset(&max_lines, &shape, None), Reset::Nothing, "set below the layer being edited: nothing to take");
    assert_eq!(mark(&max_lines, &shape), Mark::Plain);
    let over = tables(&Layer::Base, &four_three(None)).sources("style.font_size");
    assert_eq!(reset(&over, &Source::Base, Some(&default)), Reset::EditIn(shape.clone()), "a shape laid over it wins");
    assert_eq!(mark(&over, &Source::Base), Mark::Above(shape.clone()));
    let colour = base_only.sources("style.color");
    assert_eq!(reset(&colour, &Source::Base, None), Reset::Unlink { name: "accent".into() }, "it follows the palette");
    let night = tables(&Layer::Base, &four_three(Some("night"))).sources("style.color");
    assert_eq!(reset(&night, &Source::Base, None), Reset::EditIn(Source::Scheme("night".into())), "the scheme wins");
    assert_eq!(
        base_only.sources("style"),
        [(Source::Base, base_only.shown["style"].clone())],
        "a table is one row too"
    );
}

#[test]
fn a_console_look_the_preview_shows_wins_over_the_theme_with_a_hollow_dot() {
    let doc = doc(CONSOLES);
    let console = Shown { console: Some("platform:snes".into()), ..Default::default() };
    let t = Tables::new(&doc.file, ViewKind::Games, &ElPath::top(0), &Layer::Base, &console).expect("the title");
    let look = Source::Console("platform:snes".into());
    let size = t.sources("style.font_size");
    assert_eq!(mark(&size, &Source::Base), Mark::Above(look.clone()));
    assert_eq!(look.words(Some("Super Nintendo")), "the Super Nintendo look");
    let mut memory = Memory::default();
    let editing = Layer::Console("platform:snes".into());
    let t = memory.tables(&doc, ViewKind::Games, &ElPath::top(0), &editing, &Shown::default()).expect("the title");
    assert_eq!(mark(&t.sources("style.font_size"), &look), Mark::Here, "editing that look, it is set here");
    assert_eq!(t.set_by(&look), 1, "and the look changes one setting");
}

#[test]
fn a_key_the_theme_leaves_at_its_default_comes_from_no_layer_and_has_nothing_to_take_back() {
    let doc = doc("[[games.elements]]\ntype = \"text\"\nid = \"t\"\ntext = \"x\"\n");
    let t =
        Tables::new(&doc.file, ViewKind::Games, &ElPath::top(0), &Layer::Base, &Shown::default()).expect("the text");
    let size = t.sources("style.font_size");
    assert_eq!(size, vec![], "the default isn't set by the theme");
    assert_eq!(reset(&size, &Source::Base, t.defaults.get("style").and_then(|s| s.get("font_size"))), Reset::Nothing);
    assert_eq!(t.sources("text"), [(Source::Base, text("x"))]);
}
