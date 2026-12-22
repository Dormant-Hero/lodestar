//! The rows against what the model does: palette names, ranges and choices.

use super::*;

/// One step down a TOML value: a key of a table or an entry of an array.
#[derive(Clone)]
enum Step {
    Key(String),
    At(usize),
}

/// Every value of `v` that is neither a table nor an array, by the steps that reach it.
/// Elements inside it (`children`, `item_elements`) are left out: each is one of its own.
fn leaves(v: &toml::Value, at: &mut Vec<Step>, out: &mut Vec<Vec<Step>>) {
    match v {
        toml::Value::Table(t) => {
            for (k, v) in t {
                if matches!(k.as_str(), "type" | "id" | "children" | "item_elements" | "elements") {
                    continue;
                }
                at.push(Step::Key(k.clone()));
                leaves(v, at, out);
                at.pop();
            }
        }
        toml::Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                at.push(Step::At(i));
                leaves(v, at, out);
                at.pop();
            }
        }
        _ => out.push(at.clone()),
    }
}

/// The steps as a key path (`style.color`, `padding[0]`).
fn path_of(steps: &[Step]) -> String {
    let mut out = String::new();
    for s in steps {
        match s {
            Step::Key(k) if out.is_empty() => out.push_str(k),
            Step::Key(k) => {
                out.push('.');
                out.push_str(k);
            }
            Step::At(i) => out.push_str(&format!("[{i}]")),
        }
    }
    out
}

fn at_mut<'a>(v: &'a mut toml::Value, steps: &[Step]) -> &'a mut toml::Value {
    steps.iter().fold(v, |v, s| match s {
        Step::Key(k) => v.get_mut(k.as_str()).expect("a step that exists"),
        Step::At(i) => v.get_mut(*i).expect("a step that exists"),
    })
}

/// The row a key path is described by, and its path from the top of `rows`: the deepest row
/// the path reaches, so `padding.left`, `padding[0]` and `background.stops[1][0]` give
/// `padding` and `background.stops`.
pub(super) fn row_at(rows: &'static [Row], path: &str) -> Option<(String, &'static Row)> {
    let segments: Vec<&str> = path.split('.').map(|s| s.split('[').next().unwrap_or(s)).collect();
    let (mut rows, mut at, mut i) = (rows, String::new(), 0);
    loop {
        let seg = *segments.get(i)?;
        let row = rows.iter().find(|r| r.path == seg).or_else(|| rows.iter().find(|r| r.path == "*"))?;
        at.push_str(row.path);
        i += 1;
        let mut w = &row.widget;
        if let Widget::Map(entry) = w {
            if i == segments.len() {
                return Some((at, row));
            }
            at.push_str(".*");
            i += 1;
            w = entry;
        }
        if let Widget::List(entry) = w {
            w = entry;
        }
        match w.table() {
            Some(t) if i < segments.len() => {
                rows = t;
                at.push('.');
            }
            _ => return Some((at, row)),
        }
    }
}

/// A theme holding `games` as its one element, a colour and a number in its palette.
fn theme_with(element: toml::Table, desktop: Option<toml::Value>) -> toml::Table {
    let mut t: toml::Table = toml::from_str(&format!(
        "[theme]\nformat = {}\n[palette]\nhue = '#010203'\nsize = 7",
        crate::theme::model::FORMAT
    ))
    .expect("a table");
    let games = toml::Table::from_iter([("elements".to_string(), toml::Value::Array(vec![element.into()]))]);
    t.insert("games".into(), games.into());
    if let Some(d) = desktop {
        t.insert("desktop".into(), d);
    }
    t
}

/// Boxes, scroll boxes and Lodestar's controls are drawn only in the desktop window's parts.
pub(super) fn desktop_only(kind: &str) -> bool {
    !crate::theme::allow::allowed(ViewKind::Games.into(), kind)
}

/// A theme holding `element`, of `kind`, where that kind is drawn.
fn theme_for(kind: &str, element: toml::Table) -> toml::Table {
    if !desktop_only(kind) {
        return theme_with(element, None);
    }
    let part = toml::Table::from_iter([("elements".to_string(), toml::Value::Array(vec![element.into()]))]);
    let views = toml::Table::from_iter([("topbar".to_string(), part.into())]);
    let mut t =
        theme_with(toml::Table::new(), Some(toml::Table::from_iter([("views".to_string(), views.into())]).into()));
    t.remove("games");
    t
}

/// How notes and references name a key of that element.
fn element_prefix(kind: &str) -> &'static str {
    if desktop_only(kind) { "[desktop.views.topbar] e." } else { "[games] e." }
}

/// The probe that names the palette entry of the leaf's own kind: a number names `size`,
/// anything else `hue`.
fn probe(v: &toml::Value) -> toml::Value {
    let name = if matches!(v, toml::Value::Integer(_) | toml::Value::Float(_)) { "@size" } else { "@hue" };
    toml::Value::String(name.into())
}

/// Per row: whether a palette name put in its place was taken as one (`references` lists
/// it). A short form the full value doesn't use (a solid brush, a shadow's colour alone) is
/// tried as a whole too.
fn named_by_probe(
    rows: &'static [Row],
    base: &toml::Table,
    prefix: &str,
    wrap: &dyn Fn(toml::Table) -> toml::Table,
) -> Vec<(String, bool)> {
    let mut targets = Vec::new();
    leaves(&toml::Value::Table(base.clone()), &mut Vec::new(), &mut targets);
    for (k, v) in base {
        if let Some((_, row)) = row_at(rows, k)
            && v.is_table()
            && matches!(row.widget, Widget::Brush | Widget::Shorthand(Widget::Color, _))
        {
            targets.push(vec![Step::Key(k.clone())]);
        }
    }
    let mut out = Vec::new();
    for steps in targets {
        let path = path_of(&steps);
        let Some((row_path, _)) = row_at(rows, &path) else {
            // A key every element has that this kind doesn't use: tried on a kind that does.
            assert!(row_at(common::COMMON, &path).is_some(), "{prefix}{path} has no row");
            continue;
        };
        let mut t = toml::Value::Table(base.clone());
        let leaf = at_mut(&mut t, &steps);
        *leaf = probe(leaf);
        let toml::Value::Table(t) = t else { unreachable!() };
        let (file, _) = ThemeFile::load_table(&wrap(t)).expect("loads");
        let listed = file
            .references()
            .iter()
            .any(|(key, _)| key.strip_prefix(prefix).and_then(|k| row_at(rows, k)).is_some_and(|(p, _)| p == row_path));
        out.push((row_path, listed));
    }
    out
}

fn assert_references(name: &str, rows: &'static [Row], found: Vec<(String, bool)>) -> usize {
    let mut checked = std::collections::BTreeMap::<String, bool>::new();
    for (path, listed) in found {
        *checked.entry(path).or_default() |= listed;
    }
    for (path, listed) in &checked {
        let (_, row) = row_at(rows, path).expect("a row");
        assert_eq!(
            row.reference, *listed,
            "{name}: {path} names a palette entry: {listed}, its row says {}",
            row.reference
        );
    }
    checked.len()
}

#[test]
fn a_row_names_a_palette_entry_exactly_when_the_model_reads_one_there() {
    let mut rows_checked = 0;
    for e in every_kind() {
        let kind = kinds::kind(e.kind()).expect("described");
        let rows: &'static [Row] = Box::leak(rows_for_kind(kind.key).into_iter().copied().collect::<Vec<Row>>().into());
        let base = e.to_table().expect("a table");
        let found = named_by_probe(rows, &base, element_prefix(kind.key), &|t| theme_for(kind.key, t));
        rows_checked += assert_references(kind.key, rows, found);
        // A size in a box names a palette number in its word form, which the model keeps as a
        // word: it is not a reference field (it is filled where it is drawn).
        for key in ["width", "height", "row_sizes", "column_sizes"] {
            assert!(rows.iter().filter(|r| r.path == key).all(|r| !r.reference), "{key}");
        }
    }
    let file = every_section();
    let desktop = table_of(&file.desktop);
    let mut own = desktop.clone();
    own.remove("controls");
    own.remove("views");
    let found = named_by_probe(sections::DESKTOP, &own, "[desktop] ", &|t| {
        let mut f = theme_with(toml::Table::new(), Some(t.into()));
        f.remove("games");
        f
    });
    let controls: Vec<(String, bool)> = {
        let button = desktop["controls"]["button"].as_table().expect("a control").clone();
        named_by_probe(sections::CONTROL_LOOK, &button, "[desktop.controls.button] ", &|t| {
            let mut d = desktop.clone();
            d.insert("controls".into(), toml::Table::from_iter([("button".to_string(), t.into())]).into());
            let mut f = theme_with(toml::Table::new(), Some(d.into()));
            f.remove("games");
            f
        })
    };
    rows_checked += assert_references("[desktop]", sections::DESKTOP, found);
    rows_checked += assert_references("[desktop.controls]", sections::CONTROL_LOOK, controls);
    assert!(rows_checked > 300, "{rows_checked}");
}

/// The key paths of the colour rows that take a gradient (`Widget::Brush`) in `rows` and in
/// the tables they describe (`tiles.selector_color`).
fn brush_paths(rows: &[&'static Row], at: &str, out: &mut Vec<String>) {
    for row in rows {
        match row.widget {
            Widget::Brush => out.push(format!("{at}{}", row.path)),
            Widget::Table(inner) => {
                let inner: Vec<&'static Row> = inner.iter().collect();
                brush_paths(&inner, &format!("{at}{}.", row.path), out);
            }
            _ => {}
        }
    }
}

/// A key a gradient doesn't know is its own, and stops it can't read make it one value that
/// can't be read; either way the file is written back as it was.
#[test]
fn a_gradient_in_any_colour_row_of_an_element_keeps_a_key_it_doesnt_know_itself() {
    let table = |src: &str| toml::Value::Table(toml::from_str(src).expect("a table"));
    let gradients = [
        (table("stops = [['#000000', 0.0], ['#ffffff', 1.0]]\nzzkey = 1"), ".zzkey"),
        (table("stop = [['#000000', 0.0], ['#ffffff', 1.0]]"), ""),
    ];
    let mut checked = 0;
    for kind in kinds::KINDS {
        let mut paths = vec![];
        brush_paths(&rows_for_kind(kind.key), "", &mut paths);
        for (path, (gradient, note)) in paths.iter().flat_map(|p| gradients.iter().map(move |g| (p, g))) {
            let mut e: toml::Table = toml::from_str(&format!("type = '{}'\nid = 'e'", kind.key)).expect("a table");
            let (tables, last) = path.rsplit_once('.').map_or((None, path.as_str()), |(t, k)| (Some(t), k));
            let mut at = &mut e;
            for t in tables.into_iter().flat_map(|t| t.split('.')) {
                at = at.entry(t).or_insert_with(|| toml::Table::new().into()).as_table_mut().expect("a table");
            }
            at.insert(last.into(), gradient.clone());
            let (file, notes) = ThemeFile::load_table(&theme_for(kind.key, e)).expect("loads");
            let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
            // A desktop part whose element holds a value it can't read is named as a whole.
            let want = match (note.is_empty(), desktop_only(kind.key)) {
                (true, true) => "[desktop.views.topbar]".to_string(),
                _ => format!("{}{path}{note}", element_prefix(kind.key)),
            };
            assert_eq!(keys, [want], "{}", kind.key);
            let back: toml::Table = toml::from_str(&file.to_theme_toml(None).expect("written")).expect("a table");
            let element = if desktop_only(kind.key) {
                &back["desktop"]["views"]["topbar"]["elements"][0]
            } else {
                &back["games"]["elements"][0]
            };
            let written = path.split('.').fold(element, |v, k| &v[k]);
            assert_eq!(written, gradient, "{}.{path}", kind.key);
            checked += 1;
        }
    }
    assert!(checked >= 40, "{checked}");
}

/// The range the model holds a number row to (a desktop part's own range aside).
fn model_range(w: &Widget, points: bool) -> Option<Range> {
    match w {
        Widget::Number { range: Limit::Model(r), .. } => Some(*r),
        Widget::Number { range: Limit::ModelByUnit(b), .. } => Some(if points { b.points } else { b.screen }),
        Widget::List(e) | Widget::Shorthand(e, _) => model_range(e, points),
        _ => None,
    }
}

/// Every row path under `rows` whose number the model holds to a range.
fn held(rows: &[Row], at: &str, points: bool, out: &mut Vec<(String, Range)>) {
    for r in rows {
        let path = format!("{at}{}", r.path);
        if let Some(range) = model_range(&r.widget, points) {
            out.push((path.clone(), range));
        }
        if !matches!(r.widget, Widget::List(_) | Widget::Map(_))
            && let Some(sub) = r.widget.table()
        {
            held(sub, &format!("{path}."), points, out);
        }
    }
}

/// `t` with `path` set to `v` (a list of two for a list row), tables made on the way.
fn with_value(mut t: toml::Table, path: &str, v: toml::Value, list: bool) -> toml::Table {
    let mut keys: Vec<&str> = path.split('.').collect();
    let last = keys.pop().expect("a key");
    let mut at = &mut t;
    for k in keys {
        if !at.get(k).is_some_and(toml::Value::is_table) {
            at.insert(k.to_string(), toml::Table::new().into());
        }
        at = at.get_mut(k).and_then(toml::Value::as_table_mut).expect("a table");
    }
    at.insert(last.to_string(), if list { toml::Value::Array(vec![v.clone(), v]) } else { v });
    t
}

/// The keys of the element (not of elements inside it) loading held to a range.
fn clamped(kind: &str, t: toml::Table) -> Vec<(String, Range)> {
    let (_, notes) = ThemeFile::load_table(&theme_for(kind, t)).expect("loads");
    notes
        .into_iter()
        .filter_map(|n| match n.kind {
            NoteKind::Clamped { range, .. } => n.key.strip_prefix(element_prefix(kind)).map(|k| (k.to_string(), range)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_held_number_names_the_range_the_model_holds_it_to() {
    let mut tried = 0;
    for e in every_kind() {
        let kind = kinds::kind(e.kind()).expect("described");
        let rows: &'static [Row] = Box::leak(rows_for_kind(kind.key).into_iter().copied().collect::<Vec<Row>>().into());
        let base = e.to_table().expect("a table");
        let mut want = Vec::new();
        let points = desktop_only(kind.key);
        held(rows, "", points, &mut want);
        for (path, range) in want {
            let row = row_at(rows, &path).expect("a row").1;
            let list = matches!(row.widget, Widget::List(_));
            let ends = [Some(range.min - 1.0), (range.max < 1e30).then_some(range.max + 1.0)];
            for past in ends.into_iter().flatten() {
                let v = if matches!(base.get(path.as_str()), Some(toml::Value::Integer(_))) || list {
                    toml::Value::Integer(past as i64)
                } else {
                    toml::Value::Float(f64::from(past))
                };
                let notes = clamped(kind.key, with_value(base.clone(), &path, v, list));
                let mine: Vec<&(String, Range)> =
                    notes.iter().filter(|(k, _)| row_at(rows, k).is_some_and(|(p, _)| p == path)).collect();
                assert_eq!(mine.len(), if list { 2 } else { 1 }, "{}: {path} past {past}: {notes:?}", kind.key);
                assert!(mine.iter().all(|(_, r)| *r == range), "{}: {path}: {mine:?}", kind.key);
                tried += 1;
            }
        }
        // Every number of the element far out: each one the model holds is a held row.
        for far in [1e9, -1e9] {
            let mut t = toml::Value::Table(base.clone());
            let mut all = Vec::new();
            leaves(&t, &mut Vec::new(), &mut all);
            for steps in all {
                let leaf = at_mut(&mut t, &steps);
                match leaf {
                    toml::Value::Float(_) => *leaf = toml::Value::Float(far),
                    toml::Value::Integer(_) => *leaf = toml::Value::Integer(far as i64),
                    _ => {}
                }
            }
            let toml::Value::Table(t) = t else { unreachable!() };
            for (key, _) in clamped(kind.key, t) {
                let row = row_at(rows, &key).or_else(|| row_at(common::COMMON, &key)).map(|(_, r)| r);
                assert!(
                    row.is_some_and(|r| model_range(&r.widget, points).is_some()),
                    "{}: {key} is held, its row isn't",
                    kind.key
                );
            }
        }
    }
    assert!(tried > 40, "{tried}");
}

/// The words a file writes for each value of an enum. Each list comes from a `match` with no
/// catch-all, so a value the model gains doesn't compile until it is listed here.
fn words<T: serde::Serialize>(all: &[T], check: impl Fn(&T)) -> Vec<String> {
    all.iter()
        .map(|v| {
            check(v);
            toml::Value::try_from(v).expect("a word").as_str().expect("a word").to_string()
        })
        .collect()
}

fn choice_words(rows: &'static [Row], path: &str) -> Vec<String> {
    let (_, row) = row_at(rows, path).unwrap_or_else(|| panic!("{path} has a row"));
    let mut w = &row.widget;
    while let Widget::List(e) | Widget::Shorthand(_, e) = w {
        w = e;
    }
    let Widget::Choice(list) = w else { panic!("{path} is a choice") };
    list.iter().map(|(v, _)| v.to_string()).collect()
}

pub(super) fn kind_rows(key: &str) -> &'static [Row] {
    Box::leak(rows_for_kind(key).into_iter().copied().collect::<Vec<Row>>().into())
}

#[test]
fn every_choice_is_a_word_the_model_reads_and_every_word_is_a_choice() {
    use Orientation as O;
    let cases: Vec<(Vec<String>, Vec<String>)> = vec![
        (
            words(&[O::Horizontal, O::Vertical, O::Wheel, O::VerticalWheel, O::HorizontalWheel], |v| match v {
                O::Horizontal | O::Vertical | O::Wheel | O::VerticalWheel | O::HorizontalWheel => {}
            }),
            choice_words(kind_rows("carousel"), "orientation"),
        ),
        (
            words(&[Fit::Contain, Fit::Cover, Fit::Stretch], |v| match v {
                Fit::Contain | Fit::Cover | Fit::Stretch => {}
            }),
            choice_words(kind_rows("image"), "fit"),
        ),
        (
            words(
                &[Overflow::Ellipsis, Overflow::Wrap, Overflow::Scroll, Overflow::Clip, Overflow::Ticker],
                |v| match v {
                    Overflow::Ellipsis | Overflow::Wrap | Overflow::Scroll | Overflow::Clip | Overflow::Ticker => {}
                },
            ),
            choice_words(kind_rows("text"), "overflow"),
        ),
        (
            words(&[Case::None, Case::Upper, Case::Lower, Case::Title, Case::SmallCaps], |v| match v {
                Case::None | Case::Upper | Case::Lower | Case::Title | Case::SmallCaps => {}
            }),
            choice_words(kind_rows("text"), "style.case"),
        ),
        (
            words(&[Align::Left, Align::Center, Align::Right], |v| match v {
                Align::Left | Align::Center | Align::Right => {}
            }),
            choice_words(kind_rows("badges"), "align"),
        ),
        (
            words(&[VAlign::Top, VAlign::Center, VAlign::Bottom], |v| match v {
                VAlign::Top | VAlign::Center | VAlign::Bottom => {}
            }),
            choice_words(kind_rows("text"), "style.valign"),
        ),
        (
            words(&[Direction::Vertical, Direction::Horizontal], |v| match v {
                Direction::Vertical | Direction::Horizontal => {}
            }),
            choice_words(kind_rows("box"), "direction"),
        ),
        (
            words(&[StackAlign::Start, StackAlign::Center, StackAlign::End, StackAlign::Stretch], |v| match v {
                StackAlign::Start | StackAlign::Center | StackAlign::End | StackAlign::Stretch => {}
            }),
            choice_words(kind_rows("stack"), "align"),
        ),
        (
            words(&[Replay::Never, Replay::Select], |v| match v {
                Replay::Never | Replay::Select => {}
            }),
            choice_words(kind_rows("text"), "transitions.appear.replay"),
        ),
        (
            words(
                &[
                    BoxLayout::Dock,
                    BoxLayout::Grid,
                    BoxLayout::Stack,
                    BoxLayout::Wrap,
                    BoxLayout::Canvas,
                    BoxLayout::Overlay,
                    BoxLayout::Viewbox,
                ],
                |v| match v {
                    BoxLayout::Dock
                    | BoxLayout::Grid
                    | BoxLayout::Stack
                    | BoxLayout::Wrap
                    | BoxLayout::Canvas
                    | BoxLayout::Overlay
                    | BoxLayout::Viewbox => {}
                },
            ),
            choice_words(kind_rows("box"), "layout"),
        ),
        (
            words(&[Dock::Top, Dock::Bottom, Dock::Left, Dock::Right, Dock::Fill], |v| match v {
                Dock::Top | Dock::Bottom | Dock::Left | Dock::Right | Dock::Fill => {}
            }),
            choice_words(kind_rows("text"), "dock"),
        ),
        (
            words(&[HPlace::Left, HPlace::Center, HPlace::Right, HPlace::Stretch], |v| match v {
                HPlace::Left | HPlace::Center | HPlace::Right | HPlace::Stretch => {}
            }),
            choice_words(kind_rows("text"), "halign"),
        ),
        (
            words(&[VPlace::Top, VPlace::Center, VPlace::Bottom, VPlace::Stretch], |v| match v {
                VPlace::Top | VPlace::Center | VPlace::Bottom | VPlace::Stretch => {}
            }),
            choice_words(kind_rows("text"), "valign"),
        ),
        (
            words(&[TileLayer::Bottom, TileLayer::Middle, TileLayer::Top], |v| match v {
                TileLayer::Bottom | TileLayer::Middle | TileLayer::Top => {}
            }),
            choice_words(kind_rows("grid"), "tiles.selector_layer"),
        ),
        (
            words(&[CoverTitle::None, CoverTitle::Under, CoverTitle::Overlay, CoverTitle::Hover], |v| match v {
                CoverTitle::None | CoverTitle::Under | CoverTitle::Overlay | CoverTitle::Hover => {}
            }),
            choice_words(sections::DESKTOP, "cover_title"),
        ),
        (
            words(&[Side::Left, Side::Right, Side::Top, Side::Bottom], |v| match v {
                Side::Left | Side::Right | Side::Top | Side::Bottom => {}
            }),
            choice_words(sections::DESKTOP, "frame.strip.side"),
        ),
        (easings(), choice_words(kind_rows("text"), "transitions.focus.easing")),
    ];
    for (mut model, mut rows) in cases {
        model.sort();
        rows.sort();
        assert_eq!(model, rows);
    }
    // The places a list's word is shared with another enum's.
    assert_eq!(choice_words(sections::DESKTOP, "background_picture.fit"), choice_words(kind_rows("image"), "fit"));
    assert_eq!(choice_words(kind_rows("stack"), "justify"), ["start", "center", "end"]);
    assert_eq!(choice_words(kind_rows("rail"), "entries[].key"), RailEntry::KEYS);

    // Every word of every element row reads back without a note.
    for e in every_kind() {
        let rows = kind_rows(e.kind());
        let base = e.to_table().expect("a table");
        let mut paths = Vec::new();
        described(rows, "", &mut paths);
        for path in paths.iter().filter(|p| !p.contains('[') && !p.contains('*')) {
            let Some((_, row)) = row_at(rows, path) else { continue };
            let (list, choices) = match &row.widget {
                Widget::Choice(c) => (false, *c),
                Widget::List(Widget::Choice(c)) => (true, *c),
                _ => continue,
            };
            for (word, _) in choices {
                let t = with_value(base.clone(), path, toml::Value::String(word.to_string()), list);
                let (_, notes) = ThemeFile::load_table(&theme_for(e.kind(), t)).expect("loads");
                assert!(
                    !notes.iter().any(|n| matches!(n.kind, NoteKind::Unread { .. }) && n.key.contains(path.as_str())),
                    "{}: {path} = {word}: {notes:?}",
                    e.kind()
                );
            }
        }
    }
}

fn easings() -> Vec<String> {
    use Easing as E;
    let all = [
        E::Linear,
        E::QuadIn,
        E::QuadOut,
        E::QuadInOut,
        E::CubicIn,
        E::CubicOut,
        E::CubicInOut,
        E::QuartIn,
        E::QuartOut,
        E::QuartInOut,
        E::QuintIn,
        E::QuintOut,
        E::QuintInOut,
        E::SineIn,
        E::SineOut,
        E::SineInOut,
        E::ExpoIn,
        E::ExpoOut,
        E::ExpoInOut,
        E::CircleIn,
        E::CircleOut,
        E::CircleInOut,
        E::BackIn,
        E::BackOut,
        E::BackInOut,
        E::ElasticIn,
        E::ElasticOut,
        E::ElasticInOut,
        E::BounceIn,
        E::BounceOut,
        E::BounceInOut,
    ];
    words(&all, |v| match v {
        E::Linear
        | E::QuadIn
        | E::QuadOut
        | E::QuadInOut
        | E::CubicIn
        | E::CubicOut
        | E::CubicInOut
        | E::QuartIn
        | E::QuartOut
        | E::QuartInOut
        | E::QuintIn
        | E::QuintOut
        | E::QuintInOut
        | E::SineIn
        | E::SineOut
        | E::SineInOut
        | E::ExpoIn
        | E::ExpoOut
        | E::ExpoInOut
        | E::CircleIn
        | E::CircleOut
        | E::CircleInOut
        | E::BackIn
        | E::BackOut
        | E::BackInOut
        | E::ElasticIn
        | E::ElasticOut
        | E::ElasticInOut
        | E::BounceIn
        | E::BounceOut
        | E::BounceInOut => {}
    })
}
