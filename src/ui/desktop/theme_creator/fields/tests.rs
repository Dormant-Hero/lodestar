use super::*;
use crate::theme::*;

#[test]
fn the_groups_come_in_one_fixed_order() {
    let titles: Vec<&str> = Group::ALL.iter().map(|g| g.title("Carousel")).collect();
    assert_eq!(
        titles,
        ["Carousel", "Items", "Look", "Place", "When it shows", "Motion", "Does something", "Kept from the file"]
    );
    assert!(Group::ALL.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn a_row_naming_an_editor_nobody_registered_is_drawn_with_its_fallback() {
    static FALLBACK: Widget = Widget::Brush;
    let w = Widget::Editor { name: "x", fallback: &FALLBACK };
    assert!(editors::editor("x").is_none());
    assert!(matches!(w.drawn(), Widget::Brush));
}

/// Every key path the rows describe: a nested table's keys after a `.`, a list's entries as
/// `[]` and a map's as `*`.
fn described(rows: &[Row], at: &str, out: &mut Vec<String>) {
    for row in rows {
        let path = format!("{at}{}", row.path);
        out.push(path.clone());
        nested(&row.widget, &path, out);
    }
}

fn nested(w: &Widget, path: &str, out: &mut Vec<String>) {
    match w {
        Widget::List(entry) => {
            if let Some(rows) = entry.table() {
                described(rows, &format!("{path}[]."), out);
            }
        }
        Widget::Map(entry) => {
            out.push(format!("{path}.*"));
            nested(entry, &format!("{path}.*"), out);
        }
        w => {
            if let Some(rows) = w.table() {
                described(rows, &format!("{path}."), out);
            }
        }
    }
}

/// Every key path of `t`, read the way the rows read it; a key no row describes comes back
/// marked `unknown: `.
fn written(rows: &[Row], t: &toml::Table, at: &str, out: &mut Vec<String>) {
    for (k, v) in t {
        let path = format!("{at}{k}");
        match rows.iter().find(|r| r.path == k) {
            Some(row) => {
                out.push(path.clone());
                value(&row.widget, v, &path, out);
            }
            None => out.push(format!("unknown: {path}")),
        }
    }
}

fn value(w: &Widget, v: &toml::Value, path: &str, out: &mut Vec<String>) {
    match (w, v) {
        (Widget::List(entry), toml::Value::Array(items)) => {
            for item in items {
                if let (Some(rows), toml::Value::Table(t)) = (entry.table(), item) {
                    written(rows, t, &format!("{path}[]."), out);
                }
            }
        }
        (Widget::Map(entry), toml::Value::Table(t)) => {
            for item in t.values() {
                out.push(format!("{path}.*"));
                value(entry, item, &format!("{path}.*"), out);
            }
        }
        (w, toml::Value::Table(t)) => match w.table() {
            Some(rows) => written(rows, t, &format!("{path}."), out),
            None => out.push(format!("unknown: {path} is a table")),
        },
        _ => {}
    }
}

/// The paths a value has, and the paths the rows describe, each sorted and without repeats.
fn both(rows: &[Row], t: &toml::Table) -> (Vec<String>, Vec<String>) {
    let mut have = Vec::new();
    written(rows, t, "", &mut have);
    have.sort();
    have.dedup();
    let mut want = Vec::new();
    described(rows, "", &mut want);
    want.sort();
    want.dedup();
    (have, want)
}

fn table_of(v: &impl serde::Serialize) -> toml::Table {
    toml::Table::try_from(v).expect("serialises as a table")
}

fn transition() -> Transition {
    Transition {
        scale: Some(1.1),
        opacity: Some(0.5),
        translate: Some([0.1, 0.2]),
        duration_ms: 300,
        delay_ms: 50,
        easing: Easing::CubicOut,
        replay: Replay::Select,
    }
}

fn shadow() -> Shadow {
    Shadow {
        color: Some(Ref::new(Color([1, 2, 3, 4]))),
        blur: Some(Ref::new(0.01)),
        offset: Some([Ref::new(0.01), Ref::new(0.02)]),
        spread: Some(Ref::new(0.01)),
    }
}

fn gradient() -> Brush {
    Brush::Gradient(Gradient {
        stops: vec![GradientStop::new(Color::WHITE, 0.0), GradientStop::new(Color([0, 0, 0, 255]), 1.0)],
        angle: Some(45.0),
        radial: Some([0.5, 0.5, 0.5, 0.5]),
    })
}

/// Every key of a text style set, as a full literal: a key the model gains doesn't compile here
/// until it is listed.
fn text_style() -> TextStyle {
    TextStyle {
        font: Some("title".into()),
        font_size: Ref::new(0.03),
        color: Ref::new(Color([9, 9, 9, 255])),
        align: Align::Center,
        valign: VAlign::Bottom,
        case: Case::Upper,
        line_spacing: Ref::new(1.3),
        letter_spacing: Ref::new(0.1),
        shadow: Some(Shadow { spread: None, ..shadow() }),
        based_on: Some("strong".into()),
        own: every_key_own(),
        unread: Default::default(),
    }
}

/// A style based on another writes only the keys it set itself: these are all of them.
fn every_key_own() -> Own {
    let style: TextStyle = toml::from_str(
        "font = 'title'\nfont_size = 0.03\ncolor = '#090909'\nalign = 'center'\nvalign = 'bottom'\n\
         case = 'upper'\nline_spacing = 1.3\nletter_spacing = 0.1\nshadow = '#000000'\nbased_on = 'strong'",
    )
    .expect("a style");
    assert!(TextStyle::FIELDS.iter().all(|k| style.own.has(k)), "{:?}", style.own);
    style.own
}

/// Every key every element has, set, as a full literal.
fn common() -> Common {
    Common {
        name: "n".into(),
        id: "e".into(),
        pos: [0.1, 0.1],
        size: [0.2, 0.2],
        origin: [0.5, 0.5],
        z: 2.0,
        visible: false,
        opacity: Ref::new(0.5),
        rotation: 10.0,
        rotation_origin: [0.0, 0.0],
        visible_if: Some("{art.logo}".into()),
        hidden_if: Some("{art.hero}".into()),
        item_fit: Some(Fit::Cover),
        corner_radius: Some(Corners::new([0.01, 0.02, 0.03, 0.04])),
        item_background: Some(gradient()),
        item_subtext: Some("{game.source}".into()),
        blur: Ref::new(0.01),
        padding: Some(Sides::new([0.01, 0.02, 0.03, 0.04])),
        fade_ms: Some(100),
        item_caption: Some("{game.name}".into()),
        chips: true,
        mask: Some([0.1, 0.0, 0.1, 0.0]),
        controller_badge: true,
        favorite_badge: true,
        placeholder: true,
        selected_border_width: Some(Ref::new(0.005)),
        selected_radius: Some(Ref::new(0.01)),
        selected_glow: Some(Glow { color: Ref::new(Color::WHITE), blur: Ref::new(0.03) }),
        uninstalled_scrim: Some(Ref::new(Color([0, 0, 0, 99]))),
        caption_background: Some(gradient()),
        transitions: Some(Box::new(Transitions {
            focus: Some(transition()),
            unfocus: Some(transition()),
            appear: Some(transition()),
            disappear: Some(transition()),
        })),
        margin: Some(Sides::new([0.01, 0.02, 0.03, 0.04])),
        item_elements: vec![Element::Text {
            common: Common::default(),
            text: "x".into(),
            style: TextStyle::default(),
            background: None,
            overflow: Overflow::default(),
            max_lines: None,
        }],
        brightness: 0.5,
        saturation: 0.5,
        action: Some(Action::Many(vec!["play".into(), "close".into()])),
        tooltip: Some(Tooltip::View { view: "card".into() }),
        dock: Some(Dock::Top),
        cell: Some(vec![0, 1, 1, 2]),
        width: Some(Length::Word("auto".into())),
        height: Some(Length::Fixed(0.2)),
        min: Some([Ref::new(0.1), Ref::new(0.1)]),
        max: Some([Ref::new(0.9), Ref::new(0.9)]),
        halign: Some(HPlace::Center),
        valign: Some(VPlace::Bottom),
        inherit_corners: Some(false),
        shrink: true,
        extra: toml::Table::new(),
        unread: Default::default(),
    }
}

fn box_keys() -> BoxKeys {
    BoxKeys {
        layout: BoxLayout::Grid,
        row_sizes: vec![
            Track::Size(Length::Fixed(0.1)),
            Track::Limited(LimitedTrack {
                size: Length::Word("*".into()),
                min: Some(0.1),
                max: Some(0.5),
                share: Some("side".into()),
            }),
        ],
        column_sizes: vec![Track::Limited(LimitedTrack {
            size: Length::Word("2*".into()),
            min: Some(0.1),
            max: Some(0.5),
            share: Some("side".into()),
        })],
        direction: Some(Direction::Horizontal),
        gap: Some(Ref::new(0.01)),
        background: Some(gradient()),
        border_color: Some(Ref::new(Color::WHITE)),
        border_width: Some(Sides::all(0.002)),
        shadow: Some(shadow()),
        clip: true,
        repeat: Some("{game.tags}".into()),
        order: Some("name".into()),
        modal: true,
    }
}

fn grid_tiles() -> GridTiles {
    GridTiles {
        background_image: Some("back.png".into()),
        background_color: Some(Ref::new(Color::WHITE)),
        background_scale: 0.9,
        selector_image: Some("sel.png".into()),
        selector_color: Some(gradient()),
        selector_scale: 1.1,
        selector_layer: TileLayer::Middle,
        corner_radius: Corners::all(0.01),
        image_scale: 0.8,
        image_color: Some(Ref::new(Color::WHITE)),
        selected_image_color: Some(Ref::new(Color::WHITE)),
        selected_text_color: Some(Ref::new(Color::WHITE)),
        selected_text_background: Some(Ref::new(Color::WHITE)),
    }
}

fn assert_described(name: &str, rows: &[Row], t: &toml::Table) {
    let (have, want) = both(rows, t);
    assert_eq!(have, want, "{name}: the keys a full value writes and the rows' keys differ");
    let mut paths: Vec<&str> = rows.iter().map(|r| r.path).collect();
    paths.sort();
    let n = paths.len();
    paths.dedup();
    assert_eq!(paths.len(), n, "{name}: a key has two rows");
}

#[test]
fn every_shared_block_has_one_row_per_key_and_no_more() {
    assert_described("common", common::COMMON, &table_of(&common()));
    assert_described("box", common::BOX_KEYS, &table_of(&box_keys()));
    assert_described("text style", common::TEXT_STYLE, &table_of(&text_style()));
    assert_described("transition", common::TRANSITION, &table_of(&transition()));
    assert_described("grid tiles", common::GRID_TILES, &table_of(&grid_tiles()));
    let tile = Tile { size: Some([0.1, 0.1]), anchor: Some([0.5, 0.5]) };
    assert_described("tile", common::TILE, &table_of(&tile));
    assert_described("shadow", common::SHADOW, &table_of(&shadow()));
    assert_described("glow", common::GLOW, &table_of(&Glow { color: Ref::new(Color::WHITE), blur: Ref::new(0.01) }));
    let Brush::Gradient(g) = gradient() else { unreachable!() };
    assert_described("gradient", common::GRADIENT, &table_of(&g));
}

#[test]
fn the_shared_blocks_count_what_the_model_has() {
    let counts = [
        common::COMMON.len(),
        common::BOX_KEYS.len(),
        common::TEXT_STYLE.len(),
        common::TRANSITION.len(),
        common::GRID_TILES.len(),
        common::TILE.len(),
        common::SHADOW.len(),
        common::GLOW.len(),
        common::GRADIENT.len(),
    ];
    assert_eq!(counts, [47, 13, 10, 7, 13, 2, 4, 2, 3]);
    assert_eq!(TextStyle::FIELDS.len(), common::TEXT_STYLE.len());
    assert!(TextStyle::FIELDS.iter().zip(common::TEXT_STYLE).all(|(k, r)| *k == r.path));
}
