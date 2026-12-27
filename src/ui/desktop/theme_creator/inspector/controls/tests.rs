//! The controls drawn headless, and the writing net: no control asks for a change nobody made,
//! and the change each drawn row asks for is to its own key and nothing else.

use super::super::super::doc::Doc;
use super::super::super::fields::{self, KINDS, Parent, Place, Row};
use super::super::row::{self, Shows};
use super::super::units::{Base, Reading};
use super::*;
use crate::theme::{Element, ThemeFile};
use egui::{Event, PointerButton, Pos2, RawInput, Rect};
use std::collections::HashMap;
use toml::Table;

const SCREEN: Rect = Rect { min: Pos2::new(0.0, 0.0), max: Pos2::new(400.0, 6000.0) };

/// What one frame of the panel asked for, and which keys it drew.
pub(in crate::ui::desktop::theme_creator::inspector) struct Drawn {
    pub edits: Vec<Edit>,
    pub keys: Vec<String>,
    /// The field the values picker was opened for.
    pub bind: Option<BindTarget>,
    /// How wide the rows came out.
    pub width: f32,
}

fn fonts() -> Vec<String> {
    ["regular", "bold", "title"].map(str::to_string).to_vec()
}

/// Draw the rows of `e` at `place` for two frames, the second with `events`, and return what
/// the second asked for. `unfold`: every table drawn open.
pub(in crate::ui::desktop::theme_creator::inspector) fn draw(
    e: &Element,
    palette: &Palette,
    place: Place,
    top: bool,
    unfold: bool,
    events: Vec<Event>,
) -> Drawn {
    draw_found(e, palette, place, top, unfold, events, None)
}

/// `draw`, while a search that found `found` is live.
pub(in crate::ui::desktop::theme_creator::inspector) fn draw_found(
    e: &Element,
    palette: &Palette,
    place: Place,
    top: bool,
    unfold: bool,
    events: Vec<Event>,
    found: Option<&[super::super::search::Found]>,
) -> Drawn {
    let groups = HashMap::new();
    draw_shows(e, palette, place, top, unfold, events, Shows { everything: true, all: true, groups: &groups, found })
}

/// `draw`, showing what `shows` says.
pub(in crate::ui::desktop::theme_creator::inspector) fn draw_shows(
    e: &Element,
    palette: &Palette,
    place: Place,
    top: bool,
    unfold: bool,
    events: Vec<Event>,
    shows: Shows,
) -> Drawn {
    frames(e, palette, place, top, unfold, vec![vec![], events], shows, &[]).0
}

/// Draw the rows of `e` once per entry of `frames`, each frame with its events: what the last
/// frame asked for, and the texts it painted with where each starts.
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::desktop::theme_creator::inspector) fn frames(
    e: &Element,
    palette: &Palette,
    place: Place,
    top: bool,
    unfold: bool,
    frames: Vec<Vec<Event>>,
    shows: Shows,
    problems: &[Problem],
) -> (Drawn, Vec<(String, Pos2)>) {
    let ctx = egui::Context::default();
    let pal = Pal::from_palette(palette);
    let fonts = fonts();
    let kind = KINDS.iter().find(|k| k.key == e.kind()).expect("a kind with rows");
    let shown = e.to_table().expect("a table");
    let bare = Table::from_iter([("type".to_string(), Value::String(e.kind().to_string()))]);
    let defaults = Element::from_table(bare).to_table().expect("a table");
    let mut out = Drawn { edits: vec![], keys: vec![], bind: None, width: 0.0 };
    let mut texts = vec![];
    for events in frames {
        let input = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
        let (mut bind, mut pick) = (None, None);
        let mut painted = ctx.run_ui(input, |ui| {
            ui.set_width(346.0);
            let mut p = Panel {
                pal: &pal,
                palette,
                body_text: 14.0,
                fonts: &fonts,
                value: &|_| String::new(),
                condition: None,
                view: ViewKind::Games,
                base: Base::new(place.parent, place.desktop, 16.0 / 9.0),
                reading: Reading::Pixels,
                bind: &mut bind,
                pick: &mut pick,
                picked: None,
                salt: Id::unique("net"),
                top,
                unfold,
                edits: vec![],
                files: vec![],
                select: None,
                drawn: vec![],
                shows,
                toggled: None,
                held: vec![],
                marks: None,
                problems,
                flash: None,
                reveal: None,
                revealed: false,
                reset: None,
                jump: None,
                drill: None,
                gutter_unlinks: false,
            };
            row::element(ui, &mut p, kind, place, &shown, &defaults);
            out = Drawn { edits: p.edits, keys: p.drawn, bind: None, width: ui.min_rect().width() };
        });
        out.bind = bind;
        painted.textures_delta.clear();
        texts = painted
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.pos)),
                _ => None,
            })
            .collect();
    }
    (out, texts)
}

fn click(at: Pos2) -> Vec<Event> {
    press(at, PointerButton::Primary)
}

fn press(at: Pos2, button: PointerButton) -> Vec<Event> {
    let button = |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() };
    vec![Event::PointerMoved(at), button(true), button(false)]
}

/// Every element of a theme, with where it sits.
pub(in crate::ui::desktop::theme_creator::inspector) fn elements(file: &ThemeFile) -> Vec<(Element, Place, bool)> {
    fn walk(e: &Element, parent: Parent, out: &mut Vec<(Element, Place, bool)>) {
        let place = Place { parent, desktop: false, base: true };
        out.push((e.clone(), place, parent == Parent::Screen));
        let inside = match e {
            Element::Stack { .. } => Parent::Stack,
            _ => Parent::Box,
        };
        for c in e.children() {
            walk(c, inside, out);
        }
        for c in &e.common().item_elements {
            walk(c, Parent::Item, out);
        }
    }
    let mut out = vec![];
    for view in [ViewKind::Collections, ViewKind::Games, ViewKind::Details, ViewKind::Home] {
        for e in file.view(view).map_or(&[][..], |v| v.elements.as_slice()) {
            walk(e, Parent::Screen, &mut out);
        }
    }
    out
}

pub(in crate::ui::desktop::theme_creator::inspector) fn built_ins() -> Vec<(String, Doc)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/themes");
    let mut files: Vec<_> = std::fs::read_dir(&dir).expect("the built-in themes").flatten().map(|f| f.path()).collect();
    files.sort();
    files
        .into_iter()
        .filter(|f| f.extension().is_some_and(|x| x == "toml"))
        .map(|f| {
            let text = std::fs::read_to_string(&f).expect("a theme");
            let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            (name, Doc::new("t".into(), "/nonexistent/net".into(), &text).expect("a theme"))
        })
        .collect()
}

/// Values for `row` other than `now` that the model reads, the first tried first: none for a
/// row with no single value to try (a table, a list of its own, the parts inside).
pub(in crate::ui::desktop::theme_creator::inspector) fn probe(row: &Row, key: &str, now: Option<&Value>) -> Vec<Value> {
    if now.is_none() && matches!(row.ghost, fields::Ghost::Absent(_)) && !takes_text(&row.widget) {
        return vec![switched_on(row)];
    }
    let word = |w: &str| Value::String(w.to_string());
    let differs = |v: Value| (Some(&v) != now).then_some(v).into_iter().collect::<Vec<_>>();
    match row.widget {
        Widget::Number { range, step } => {
            let ends = match range {
                Limit::Widget(r) => Some(r),
                limit => limit.held(Units::Screen),
            };
            let fits = |x: f32| ends.is_none_or(|r| r.min <= x && x <= r.max);
            let whole = matches!(now, Some(Value::Integer(_))) || (now.is_none() && step >= 1.0);
            [2.0f32, 3.0, 1.0, 0.25, 0.5]
                .into_iter()
                .filter(|x| fits(*x))
                .map(|x| number_value(x, now.filter(|_| whole), if whole { 1.0 } else { 0.0 }))
                .filter(|v| Some(v) != now)
                .collect()
        }
        Widget::Points2 => differs(Value::Array(vec![Value::Float(0.125), Value::Float(0.25)])),
        Widget::Sides4 | Widget::Corners4 if row.widget.side(key.rsplit('.').next().unwrap_or("")).is_some() => {
            differs(Value::Float(0.0125))
        }
        // Four values fold out as a row each; the key's own row is their summary.
        Widget::Sides4 | Widget::Corners4 if matches!(now, Some(Value::Array(_))) => vec![],
        Widget::Sides4 | Widget::Corners4 => differs(Value::Float(0.0125)),
        Widget::Text | Widget::Binding | Widget::Condition => {
            differs(word(if key.ends_with("id") { "probe" } else { "probe words" }))
        }
        Widget::Picture | Widget::Chain => differs(word("probe.png")),
        Widget::Font => ["bold", "title"].into_iter().map(word).filter(|v| Some(v) != now).collect(),
        Widget::Color | Widget::Brush => differs(word("#123456")),
        Widget::Bool => vec![Value::Boolean(!now.and_then(Value::as_bool).unwrap_or(false))],
        Widget::Choice(c) => c.iter().map(|(w, _)| word(w)).filter(|v| Some(v) != now).collect(),
        Widget::Shorthand(short, _) if !matches!(now, Some(Value::Table(_))) && !matches!(short, Widget::Text) => {
            probe(&Row { widget: *short, ..*row }, key, now)
        }
        Widget::List(Widget::Choice(c)) => differs(Value::Array(vec![word(c[0].0)])),
        _ => vec![],
    }
}

/// The key paths whose values differ between `a` and `b` (a list counts as one value).
fn changed(a: &Table, b: &Table, at: &str, out: &mut Vec<String>) {
    for k in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
        let path = format!("{at}{k}");
        let empty = Table::new();
        match (a.get(k), b.get(k)) {
            (Some(Value::Table(x)), Some(Value::Table(y))) => changed(x, y, &format!("{path}."), out),
            (None, Some(Value::Table(y))) => changed(&empty, y, &format!("{path}."), out),
            (Some(Value::Table(x)), None) => changed(x, &empty, &format!("{path}."), out),
            (x, y) if x != y => out.push(path),
            _ => {}
        }
    }
}

/// The value at a key path of an element table, a side or corner as its four-value key.
fn at<'a>(t: &'a Table, key: &str) -> Option<&'a Value> {
    super::super::layers::value_at(t, key)
}

/// The writing net over every element of `doc`: (a) drawn as if the user acted, but with
/// nothing done, nothing is asked for; (b) a click on empty panel space asks for nothing; (c)
/// each drawn row's own change reaches its key and nothing else. Returns the rows tried.
fn net(name: &str, doc: &Doc, wrong: &mut Vec<String>) -> usize {
    let mut tried = 0;
    for (e, place, top) in elements(&doc.file) {
        if matches!(e, Element::Unknown { .. }) {
            continue;
        }
        let what = format!("{name}: {} “{}”", e.kind(), e.common().name);
        FORCE_ACTED.with(|f| f.set(true));
        for unfold in [false, true] {
            let still = draw(&e, &doc.file.palette, place, top, unfold, vec![]);
            assert_eq!(still.edits, vec![], "{what}: asked for a change nobody made");
        }
        FORCE_ACTED.with(|f| f.set(false));
        let away = draw(&e, &doc.file.palette, place, top, false, click(Pos2::new(395.0, 5990.0)));
        assert_eq!(away.edits, vec![], "{what}: a click on empty space changed it");

        let drawn = draw(&e, &doc.file.palette, place, top, true, vec![]);
        let rows = fields::rows_for_kind(e.kind());
        let before = e.to_table().expect("a table");
        let unread = e.unread_values().count();
        for key in &drawn.keys {
            let Some(row) = fields::row_at(&rows, key) else { panic!("{what}: “{key}” has no row") };
            let side = key.rsplit_once('.').filter(|(_, s)| row.widget.side(s).is_some()).map(|(head, _)| head);
            let now = match side {
                Some(head) => at(&before, head).and_then(Value::as_array).and_then(|a| a.first()),
                None => at(&before, key),
            };
            let tries = probe(row, key, now);
            if tries.is_empty() {
                continue;
            }
            // The first value that changes something: a value equal to the model's default of
            // a key it doesn't write changes nothing, as it should.
            let mut found = None;
            for value in tries {
                let mut edited = e.clone();
                crate::ui::desktop::theme_creator::ops::keys::put_in(&mut edited, key, Some(value.clone()));
                let mut diff = vec![];
                changed(&before, &edited.to_table().expect("a table"), "", &mut diff);
                if !diff.is_empty() {
                    found = Some((value, edited, diff));
                    break;
                }
            }
            let Some((value, edited, diff)) = found else {
                wrong.push(format!("{what}: “{key}”: no value changed anything"));
                continue;
            };
            // A key inside a table the element doesn't hold yet sets that table up with it.
            let mut own = side.unwrap_or(key).to_string();
            let steps: Vec<&str> = key.split('.').collect();
            if let Some(n) = (1..steps.len()).find(|n| at(&before, &steps[..*n].join(".")).is_none()) {
                own = steps[..n].join(".");
            }
            let say = |why: String| format!("{what}: “{key}” = {value} {why}");
            if !diff.iter().all(|d| *d == own || d.starts_with(&format!("{own}."))) {
                wrong.push(say(format!("changed {diff:?}")));
            } else if edited.unread_values().count() != unread {
                wrong.push(say("can't be read".into()));
            }
            tried += 1;
        }
    }
    tried
}

#[test]
fn every_row_of_every_built_in_writes_its_own_key_and_only_when_asked() {
    let (mut tried, mut wrong) = (0, vec![]);
    for (name, doc) in built_ins() {
        tried += net(&name, &doc, &mut wrong);
    }
    assert!(wrong.is_empty(), "{} rows wrong:\n{}", wrong.len(), wrong.join("\n"));
    assert!(tried > 2_000, "{tried} rows tried");
}

/// The import sample: every 7th of the imported themes by folder name. They live outside the
/// repository (`LODESTAR_IMPORTS`), so this runs only when asked for.
#[test]
#[ignore = "needs the imported themes: LODESTAR_IMPORTS=<folder> cargo test --release -- --ignored"]
fn every_row_of_the_import_sample_writes_its_own_key_and_only_when_asked() {
    let dir = std::env::var("LODESTAR_IMPORTS").expect("LODESTAR_IMPORTS names the imported themes' folder");
    let mut folders: Vec<_> =
        std::fs::read_dir(dir).expect("a folder").flatten().map(|f| f.path()).filter(|f| f.is_dir()).collect();
    folders.sort();
    let sample: Vec<_> = folders.iter().step_by(7).collect();
    assert_eq!(sample.len(), 12, "every 7th of 84");
    let mut wrong = vec![];
    for f in sample {
        let text = std::fs::read_to_string(f.join("theme.toml")).expect("a theme");
        let doc = Doc::new("t".into(), f.clone(), &text).expect("a theme");
        net(&f.display().to_string(), &doc, &mut wrong);
    }
    assert!(wrong.is_empty(), "{} rows wrong:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn every_kind_draws_each_of_its_rows_at_its_defaults() {
    FORCE_ACTED.with(|f| f.set(true));
    for kind in KINDS {
        let bare = Table::from_iter([("type".to_string(), Value::String(kind.key.to_string()))]);
        let e = Element::from_table(bare);
        let desktop = matches!(kind.key, "box" | "scroll" | "slot");
        let place = Place { parent: if desktop { Parent::Box } else { Parent::Screen }, desktop, base: true };
        let drawn = draw(&e, &Palette::default(), place, true, true, vec![]);
        assert_eq!(drawn.edits, vec![], "{}", kind.key);
        assert!(drawn.keys.iter().any(|k| k == "name"), "{}: {:?}", kind.key, drawn.keys);
        assert!(drawn.keys.len() > 15, "{}: {:?}", kind.key, drawn.keys);
    }
    FORCE_ACTED.with(|f| f.set(false));
}

#[test]
fn a_click_on_a_control_asks_for_its_change() {
    let row = Row::new("shrink", "Gives way", fields::Group::Place, Widget::Bool, "Gives way.");
    let ctx = egui::Context::default();
    let palette = Palette::default();
    let pal = Pal::from_palette(&palette);
    let fonts = fonts();
    let mut edits = vec![];
    let mut at = Pos2::ZERO;
    for events in [vec![], vec![], click(Pos2::ZERO)] {
        let events = if events.is_empty() { events } else { click(at) };
        let input = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
        let (mut bind, mut pick) = (None, None);
        ctx.run_ui(input, |ui| {
            let mut p = Panel {
                pal: &pal,
                palette: &palette,
                body_text: 14.0,
                fonts: &fonts,
                value: &|_| String::new(),
                condition: None,
                view: ViewKind::Games,
                base: Base::new(Parent::Screen, false, 16.0 / 9.0),
                reading: Reading::Pixels,
                bind: &mut bind,
                pick: &mut pick,
                picked: None,
                salt: Id::unique("click"),
                top: true,
                unfold: false,
                edits: vec![],
                files: vec![],
                select: None,
                drawn: vec![],
                shows: Shows { everything: true, all: true, groups: &HashMap::new(), found: None },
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
            let r = ui.horizontal(|ui| control(ui, &mut p, &row, "shrink", Some(&Value::Boolean(false)))).response;
            at = r.rect.left_center() + vec2(8.0, 0.0);
            edits = p.edits;
        })
        .textures_delta
        .clear();
    }
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!((edits[0].key.as_str(), &edits[0].value), ("shrink", &Some(Value::Boolean(true))), "a tick box");
}

#[test]
fn the_values_picker_is_asked_for_with_the_kind_of_screen_its_field_is_of() {
    let e = Element::from_table(toml::from_str("type = 'text'\ntext = '{game.name}'").expect("a table"));
    let groups = HashMap::new();
    let drawn = |desktop, events| {
        let shows = Shows { everything: true, all: true, groups: &groups, found: None };
        let place = Place { parent: Parent::Screen, desktop, base: true };
        frames(&e, &Palette::default(), place, true, false, events, shows, &[])
    };
    for desktop in [false, true] {
        let (_, texts) = drawn(desktop, vec![vec![], vec![]]);
        let button = texts.iter().find(|(t, _)| t == "＋ Value").expect("its button").1;
        let (asked, _) = drawn(desktop, vec![vec![], vec![], click(button + vec2(4.0, 4.0))]);
        assert_eq!(asked.bind.map(|b| (b.kind, b.desktop)), Some((Use::Text, desktop)));
    }
}

#[test]
fn a_picture_brought_in_for_a_tile_lands_at_its_key() {
    let mut grid = Element::from_table(Table::from_iter([("type".to_string(), Value::String("grid".into()))]));
    super::super::set_slot(&mut grid, Slot::Key("tiles.selector_image".into()), "images/focus.png".into());
    let t = grid.to_table().expect("a table");
    assert_eq!(at(&t, "tiles.selector_image"), Some(&Value::String("images/focus.png".into())));
    let mut image =
        Element::from_table(toml::from_str("type = 'image'\npath = ['{art.logo}', 'b.png']").expect("a table"));
    super::super::set_slot(&mut image, Slot::Key("path".into()), "a.png".into());
    let path = image.to_table().expect("a table")["path"].clone();
    assert_eq!(
        path,
        Value::Array(vec![Value::String("a.png".into()), Value::String("b.png".into())]),
        "the first of a list"
    );
}

#[test]
fn a_colour_edited_over_a_palette_colour_is_kept_as_the_author_left_it() {
    let palette = Palette::default();
    let accent = palette.accent;
    let linked = || {
        let mut r = Ref::named("accent", None);
        r.fill(accent);
        r
    };
    let written = |c: &Ref<Color>| Value::try_from(c).expect("a value");
    let mut typed = linked();
    typed.set(Color([1, 2, 3, 255]));
    settle(&linked(), &mut typed, &palette);
    assert_eq!(written(&typed), Value::String("#010203".into()), "another colour stops following");
    let mut lighter = linked();
    lighter.set(accent.with_alpha(0x80));
    settle(&linked(), &mut lighter, &palette);
    assert_eq!(written(&lighter), Value::String("@accent/80".into()), "only its transparency changed");
    let mut picked = Ref::named("accent", Some(0));
    picked.fill(accent);
    settle(&Ref::new(Color([0, 0, 0, 0])), &mut picked, &palette);
    assert_eq!(written(&picked), Value::String("@accent".into()), "not an invisible link");
}

#[test]
fn a_label_opens_one_menu_with_either_mouse_button() {
    let text = Element::from_table(Table::from_iter([("type".to_string(), Value::String("text".into()))]));
    let place = Place { parent: Parent::Screen, desktop: false, base: true };
    let groups = HashMap::new();
    let shows = Shows { everything: true, all: true, groups: &groups, found: None };
    let palette = Palette::default();
    let name = KINDS.iter().find(|k| k.key == "text").and_then(|k| k.rows().into_iter().find(|r| r.path == "name"));
    let name = name.expect("a text has a name");
    let (_, texts) = frames(&text, &palette, place, true, false, vec![vec![]], shows, &[]);
    let (_, at) = texts.iter().find(|(t, _)| t == name.label).expect("the name's label");
    for button in [PointerButton::Primary, PointerButton::Secondary] {
        let clicked = vec![vec![], press(*at + vec2(4.0, 6.0), button), vec![]];
        let (_, texts) = frames(&text, &palette, place, true, false, clicked, shows, &[]);
        let menus = texts.iter().filter(|(t, _)| t == name.help).count();
        assert_eq!(menus, 1, "{button:?}: the name's help drawn {menus} times");
    }
}

#[test]
fn a_number_switched_on_starts_from_what_it_showed() {
    let file: Vec<&'static Row> = fields::rows_for_file().iter().collect();
    let on = |path: &str| switched_on(fields::row_at(&file, path).expect("a row"));
    assert_eq!(on("desktop.window_radius"), Value::Float(8.0));
    assert_eq!(on("desktop.details_background_fade"), Value::Float(0.65));
    assert_eq!(on("desktop.cover_gap"), Value::Float(0.0), "a default that isn't a number starts at 0");
}

#[test]
fn a_colour_offers_its_own_unlink_only_when_the_gutter_has_none() {
    let row = Row::new("color", "Colour", fields::Group::Look, Widget::Color, "Its colour.");
    let palette = Palette::default();
    let pal = Pal::from_palette(&palette);
    let fonts = fonts();
    let linked = Value::String("@accent".into());
    for gutter_unlinks in [false, true] {
        let ctx = egui::Context::default();
        let (mut bind, mut pick) = (None, None);
        let mut painted = ctx.run_ui(RawInput { screen_rect: Some(SCREEN), ..Default::default() }, |ui| {
            let mut p = Panel {
                pal: &pal,
                palette: &palette,
                body_text: 14.0,
                fonts: &fonts,
                value: &|_| String::new(),
                condition: None,
                view: ViewKind::Games,
                base: Base::new(Parent::Screen, false, 16.0 / 9.0),
                reading: Reading::Pixels,
                bind: &mut bind,
                pick: &mut pick,
                picked: None,
                salt: Id::unique("unlink"),
                top: true,
                unfold: false,
                edits: vec![],
                files: vec![],
                select: None,
                drawn: vec![],
                shows: Shows { everything: true, all: true, groups: &HashMap::new(), found: None },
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
                gutter_unlinks,
            };
            ui.horizontal(|ui| control(ui, &mut p, &row, "color", Some(&linked)));
        });
        painted.textures_delta.clear();
        let chains = painted
            .shapes
            .iter()
            .filter(|c| matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == "⛓"))
            .count();
        assert_eq!(chains, usize::from(!gutter_unlinks), "gutter unlinks: {gutter_unlinks}");
    }
}

#[test]
fn only_a_pictures_own_path_offers_the_games_background() {
    let offers = |view, key| picture_sources(view, key).iter().any(|(k, _)| *k == "{game.backdrop}");
    assert!(offers(ViewKind::Games, "path") && offers(ViewKind::Details, "path"));
    assert!(!offers(ViewKind::Games, "item_image"), "a list's items are drawn without it");
    assert!(!offers(ViewKind::Collections, "path"), "no game there");
    let added = crate::ui::desktop::theme_creator::bindings::ALL.iter().find(|b| b.key == "game.backdrop");
    assert_ne!(added.map(|b| b.kind), Some(Use::Picture), "＋ Value adds to a text: never offered there");
}

#[test]
fn a_picture_shows_now_by_its_files_name() {
    let path = "/home/someone/.local/share/Steam/appcache/librarycache/1/library_600x900.jpg";
    assert_eq!(now_line(path, Use::Picture), "Now: a picture (library_600x900.jpg)");
    assert_eq!(now_line("Old School RuneScape", Use::Text), "Now: Old School RuneScape");
    assert_eq!(now_line(" ", Use::Picture), "Now: (empty for this game)");
    assert_eq!(now_line(path, Use::Flag), "Now: …/library_600x900.jpg");
    assert_eq!(now_line(path, Use::Text), "Now: …/library_600x900.jpg");
    assert_eq!(now_line("/home/someone/Games/Old School/run.sh", Use::Text), "Now: …/run.sh");
    assert_eq!(now_line("/ 2 == 2", Use::Flag), "Now: / 2 == 2");
    assert_eq!(now_line("/r/games/ news", Use::Text), "Now: /r/games/ news");
}

#[test]
fn a_condition_says_whether_it_holds_and_what_its_values_are() {
    let values = |v: &[(&str, &str)]| v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
    assert_eq!(
        condition_line(false, &values(&[("game.installed", ""), (" game.favorite ", " ")])),
        "Now: false · {game.installed} is empty (false) · { game.favorite } is empty (false)"
    );
    assert_eq!(
        condition_line(true, &values(&[("game.played", "true"), ("art.logo", "/home/someone/art/logo.png")])),
        "Now: true · {game.played} is “true” · {art.logo} is “…/logo.png”"
    );
    assert_eq!(
        condition_line(true, &values(&[("game.year", ""), ("game.genres[3]", ""), ("game.nmae", "")])),
        "Now: true · {game.year} is empty · {game.genres[3]} is empty · {game.nmae} is empty"
    );
    assert_eq!(condition_line(true, &[]), "Now: true");
}

#[test]
fn a_condition_drawn_with_nothing_to_read_it_has_no_line_under_it() {
    let place = Place { parent: Parent::Screen, desktop: false, base: true };
    let groups = HashMap::new();
    let shows = Shows { everything: true, all: true, groups: &groups, found: None };
    let next = |toml: &str| {
        let e = Element::from_table(toml::from_str(toml).expect("a table"));
        let (_, texts) = frames(&e, &Palette::default(), place, true, true, vec![vec![]], shows, &[]);
        texts.into_iter().find(|(t, _)| t == "Hidden when").expect("the row under the condition").1
    };
    assert_eq!(next("type = 'text'\nvisible_if = '{game.favorite}'"), next("type = 'text'"));
}
