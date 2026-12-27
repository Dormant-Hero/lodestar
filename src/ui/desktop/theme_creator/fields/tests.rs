use super::*;
use crate::theme::limits::Range;
use crate::theme::notes::NoteKind;
use crate::theme::*;

mod applies;
pub(in crate::ui::desktop::theme_creator) mod arms;
mod forms;
mod main;
mod measure;
mod model;
mod regions;

#[test]
fn the_groups_come_in_one_fixed_order() {
    let titles: Vec<&str> = Group::ALL.iter().map(|g| g.title("Carousel")).collect();
    assert_eq!(
        titles,
        ["Carousel", "Items", "Look", "Place", "When it shows", "Motion", "Does something", "Kept from the file"]
    );
    assert!(Group::ALL.windows(2).all(|w| w[0] < w[1]));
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
        let named = rows.iter().find(|r| r.path == k);
        let (row, path) = match named {
            Some(row) => (Some(row), path),
            None => (rows.iter().find(|r| r.path == "*"), format!("{at}*")),
        };
        match row {
            Some(row) => {
                out.push(path.clone());
                value(&row.widget, v, &path, out);
            }
            None => out.push(format!("unknown: {at}{k}")),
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
        (Widget::Children, _) => {}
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
        unread: Default::default(),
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
        unread: Default::default(),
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
        shadow: Some(Box::new(Shadow { spread: None, ..shadow() })),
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
        corner_radius: Some(Box::new(Corners::new([0.01, 0.02, 0.03, 0.04]))),
        item_background: Some(Box::new(gradient())),
        item_subtext: Some("{game.source}".into()),
        blur: Ref::new(0.01),
        padding: Some(Box::new(Sides::new([0.01, 0.02, 0.03, 0.04]))),
        fade_ms: Some(100),
        item_caption: Some("{game.name}".into()),
        chips: true,
        mask: Some([0.1, 0.0, 0.1, 0.0]),
        controller_badge: true,
        favorite_badge: true,
        placeholder: true,
        selected_border_width: Some(Ref::new(0.005)),
        selected_radius: Some(Ref::new(0.01)),
        selected_glow: Some(Box::new(Glow {
            color: Ref::new(Color::WHITE),
            blur: Ref::new(0.03),
            unread: Default::default(),
        })),
        uninstalled_scrim: Some(Ref::new(Color([0, 0, 0, 99]))),
        caption_background: Some(Box::new(gradient())),
        transitions: Some(Box::new(Transitions {
            focus: Some(transition()),
            unfocus: Some(transition()),
            appear: Some(transition()),
            disappear: Some(transition()),
            unread: Default::default(),
        })),
        margin: Some(Box::new(Sides::new([0.01, 0.02, 0.03, 0.04]))),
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
        action: Some(Box::new(Action::Many(vec!["play".into(), "close".into()]))),
        tooltip: Some(Box::new(Tooltip::View { view: "card".into() })),
        states: Some(Box::new([State {
            when: Some("{self.hovered}".into()),
            set: toml::toml! { opacity = 0.5 },
            extra: toml::Table::new(),
        }])),
        active_if: Some("{var.tab} == 1".into()),
        dock: Some(Dock::Top),
        cell: Some(vec![0, 1, 1, 2]),
        width: Some(Length::Word("auto".into())),
        height: Some(Length::Fixed(0.2)),
        min: Some(Box::new([Ref::new(0.1), Ref::new(0.1)])),
        max: Some(Box::new([Ref::new(0.9), Ref::new(0.9)])),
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
        shadow: Some(Box::new(shadow())),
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
        unread: Default::default(),
    }
}

/// Fails with the keys only one side has.
fn assert_same(name: &str, have: &[String], want: &[String]) {
    let only_written: Vec<&String> = have.iter().filter(|k| !want.contains(k)).collect();
    let only_described: Vec<&String> = want.iter().filter(|k| !have.contains(k)).collect();
    assert!(
        only_written.is_empty() && only_described.is_empty(),
        "{name}: written but not described {only_written:?}, described but not written {only_described:?}"
    );
}

fn assert_described(name: &str, rows: &[Row], t: &toml::Table) {
    let (have, want) = both(rows, t);
    assert_same(name, &have, &want);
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
    assert_described(
        "glow",
        common::GLOW,
        &table_of(&Glow { color: Ref::new(Color::WHITE), blur: Ref::new(0.01), unread: Default::default() }),
    );
    let Brush::Gradient(g) = gradient() else { unreachable!() };
    assert_described("gradient", common::GRADIENT, &table_of(&g));
}

#[test]
fn every_shared_row_is_shown_for_some_kind() {
    let unused = |r: &&Row| !kinds::KINDS.iter().any(|k| k.uses(r.path));
    let paths: Vec<&str> = common::COMMON.iter().filter(unused).map(|r| r.path).collect();
    assert!(paths.is_empty(), "{paths:?}");
}

/// A row whose control moves in steps under a whole number starts the key as a decimal: a
/// key that holds a whole number stays one when the control changes it, so "1" would only ever
/// move to 0, 1, 2 ….
#[test]
fn a_row_that_takes_fractions_starts_with_one() {
    let shared = [common::COMMON, common::BOX_KEYS, common::TEXT_STYLE, common::TRANSITION, common::GRID_TILES];
    let rows = kinds::KINDS.iter().flat_map(|k| k.rows()).chain(shared.into_iter().flatten());
    let mut whole = vec![];
    for r in rows {
        if let (Widget::Number { step, .. }, Some(adds)) = (&r.widget, r.adds)
            && *step < 1.0
            && adds.parse::<i64>().is_ok()
        {
            whole.push(r.path);
        }
    }
    assert!(whole.is_empty(), "{whole:?}");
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
    assert_eq!(counts, [49, 13, 10, 7, 13, 2, 4, 2, 3]);
    assert_eq!(TextStyle::FIELDS.len(), common::TEXT_STYLE.len());
    assert!(TextStyle::FIELDS.iter().zip(common::TEXT_STYLE).all(|(k, r)| *k == r.path));
}

/// Keys a release after the format-3 one first reads say so, and no state may change them.
#[test]
fn element_states_are_read_since_their_release_and_never_set_by_a_state() {
    for key in ["states", "active_if"] {
        let row = common::COMMON.iter().find(|r| r.path == key).expect(key);
        assert_eq!((row.since, row.overridable), ("0.19.0", false), "{key}");
        assert!(matches!(row.applies, Applies::DesktopView), "{key}");
    }
    assert_eq!(common::COMMON.iter().filter(|r| r.since != FORMAT_3_RELEASE).count(), 2);
}

fn color() -> Ref<Color> {
    Ref::new(Color([10, 20, 30, 255]))
}

/// One element of every kind with every key set, each a full literal: a key or a kind the
/// model gains doesn't compile here until it is listed.
fn every_kind() -> Vec<Element> {
    let c = common;
    let text = || "{game.name}".to_string();
    vec![
        Element::Image {
            common: c(),
            path: Chain(vec!["{art.hero}".into(), "bg.png".into()]),
            fit: Fit::Cover,
            tint: Some(gradient()),
            tile: Some(Tile { size: Some([0.1, 0.1]), anchor: Some([0.0, 0.0]) }),
            overlay: Some(gradient()),
            fallback_text: Some(text()),
            fallback_style: Some(text_style()),
            shadow: Some(Box::new(shadow())),
            video_delay: 1.5,
            video_fade: 0.5,
            video_plays: 2,
        },
        Element::Text {
            common: c(),
            text: text(),
            style: text_style(),
            background: Some(gradient()),
            overflow: Overflow::Wrap,
            max_lines: Some(3),
        },
        Element::Rect {
            common: c(),
            color: gradient(),
            border_color: Some(color()),
            border_width: Sides::all(0.01),
            fill: Some("{game.achievementspercent}".into()),
            track: Some(color()),
            shadow: Some(Box::new(shadow())),
        },
        Element::Carousel {
            common: c(),
            orientation: Orientation::Wheel,
            item_size: [0.1, 0.2],
            visible_items: 7.0,
            item_image: Chain(vec!["{art.cover}".into(), "{art.icon}".into()]),
            item_text: text(),
            item_text_style: text_style(),
            selected_scale: 1.3,
            unselected_opacity: 0.4,
            background: Some(gradient()),
            item_align: 0.2,
            selected_position: 0.3,
            wheel_angle: 20.0,
            selected_border: Some(color()),
            wheel_origin: Some([-2.0, 0.5]),
            wheel_align: Some(0.3),
            cross_offset: 0.1,
            items_around: Some([2, 3]),
            item_tint: Some(color()),
            selected_margins: Some([0.01, 0.02]),
        },
        Element::Grid {
            common: c(),
            columns: Columns::Fit,
            item_aspect: 1.2,
            spacing: Ref::new(0.03),
            item_image: Chain(vec!["{art.cover}".into(), "{art.icon}".into()]),
            item_text: text(),
            item_text_style: text_style(),
            show_labels: true,
            selected_scale: 1.2,
            selected_border: Some(color()),
            unselected_opacity: 0.5,
            tiles: Some(Box::new(grid_tiles())),
        },
        Element::TextList {
            common: c(),
            item_text: text(),
            style: text_style(),
            selected_color: Some(color()),
            selector_color: Some(gradient()),
            selector_image: Some("bar.png".into()),
            row_height: 2.0,
            item_padding: Ref::new(0.01),
            favorite_color: Some(color()),
            selector_width: Some(Ref::new(0.01)),
            selector_offset: Ref::new(0.01),
            selected_background: Some(color()),
            selected_background_margins: Some([0.01, 0.01]),
        },
        Element::Rating {
            common: c(),
            value: "{game.score}".into(),
            filled_path: Some("on.png".into()),
            unfilled_path: Some("off.png".into()),
            color: color(),
        },
        Element::DateTime {
            common: c(),
            value: "{game.added}".into(),
            style: text_style(),
            clock: true,
            format: "%H:%M".into(),
            background: Some(gradient()),
        },
        Element::Rail {
            common: c(),
            entries: vec![RailEntry {
                key: "home".into(),
                label: "Start".into(),
                icon: Some("star".into()),
                unread: Default::default(),
            }],
            style: text_style(),
            row_height: 3.0,
            current_color: Some(color()),
            selector_color: Some(gradient()),
            background: Some(gradient()),
            compact: true,
        },
        Element::Rows {
            common: c(),
            rows: vec!["all".into()],
            max_rows: 3,
            row_items: 10,
            item_size: [0.1, 0.2],
            spacing: Ref::new(0.01),
            row_spacing: Ref::new(0.02),
            title: "{collection.key}".into(),
            title_style: text_style(),
            item_image: Chain(vec!["{art.cover}".into(), "{art.icon}".into()]),
            item_text: text(),
            item_text_style: text_style(),
            selected_scale: 1.1,
            selected_border: Some(color()),
            unselected_opacity: 0.3,
        },
        Element::Badges {
            common: c(),
            slots: vec!["completed".into()],
            column: true,
            lines: 2,
            per_line: 3,
            badge_gap: [Ref::new(0.01), Ref::new(0.02)],
            align: Align::Right,
            icons: [("favorite".to_string(), "star.png".to_string())].into(),
            color: Some(color()),
        },
        Element::Stack {
            common: c(),
            direction: Direction::Horizontal,
            gap: Ref::new(0.01),
            align: StackAlign::Center,
            justify: StackAlign::End,
            children: vec![Element::Slot { common: Common::default(), slot: "play".into() }],
            background: Some(gradient()),
            border_color: Some(color()),
            border_width: Sides::all(0.01),
            max_width: Ref::new(0.5),
            shadow: Some(Box::new(shadow())),
        },
        Element::HelpBar {
            common: c(),
            style: text_style(),
            icon_color: Some(color()),
            background: Some(gradient()),
            buttons: vec!["a".into()],
            entry_spacing: Some(Ref::new(0.01)),
            label_spacing: Some(Ref::new(0.01)),
            button_scale: Some(1.5),
            glyphs: true,
        },
        Element::Box {
            keys: box_keys(),
            common: c(),
            children: vec![Element::Slot { common: Common::default(), slot: "play".into() }],
        },
        Element::Scroll {
            keys: box_keys(),
            common: c(),
            children: vec![Element::Slot { common: Common::default(), slot: "search".into() }],
        },
        Element::Slot { common: c(), slot: "play".into() },
    ]
}

/// Every kind a theme can name is in `every_kind` (an `Unknown` is what Lodestar can't read).
fn listed(e: &Element) -> bool {
    match e {
        Element::Image { .. }
        | Element::Text { .. }
        | Element::Rect { .. }
        | Element::Carousel { .. }
        | Element::Grid { .. }
        | Element::TextList { .. }
        | Element::Rating { .. }
        | Element::DateTime { .. }
        | Element::Rail { .. }
        | Element::Rows { .. }
        | Element::Badges { .. }
        | Element::Stack { .. }
        | Element::HelpBar { .. }
        | Element::Box { .. }
        | Element::Scroll { .. }
        | Element::Slot { .. } => true,
        Element::Unknown { .. } => false,
    }
}

#[test]
fn every_kind_has_one_row_per_key_of_its_own_and_no_more() {
    let all = every_kind();
    assert!(all.iter().all(listed));
    let mut keys: Vec<&str> = all.iter().map(Element::kind).collect();
    keys.sort();
    let mut described: Vec<&str> = kinds::KINDS.iter().map(|k| k.key).collect();
    described.sort();
    assert_eq!(keys, described, "every kind has rows, and nothing else does");
    let mut own = 0;
    for e in &all {
        let kind = kinds::kind(e.kind()).expect("described");
        let mut t = e.to_table().expect("an element writes a table");
        t.remove("type");
        t.retain(|k, _| !common::COMMON.iter().any(|r| r.path == k));
        if kind.boxed {
            t.retain(|k, _| !common::BOX_KEYS.iter().any(|r| r.path == k));
        }
        assert_described(kind.key, kind.own, &t);
        own += kind.own.len();
        for keys in kind.shared {
            for key in *keys {
                assert!(common::COMMON.iter().any(|r| r.path == *key), "{}: no shared key {key}", kind.key);
            }
        }
    }
    assert_eq!(own, 123, "the kinds' own keys");
}

#[test]
fn a_kind_lists_its_name_first_then_its_own_keys_then_the_rest() {
    let rows: Vec<&str> = rows_for_kind("rect").iter().map(|r| r.path).collect();
    assert_eq!(rows[..3], ["name", "id", "color"]);
    assert!(rows.contains(&"corner_radius") && !rows.contains(&"blur"), "{rows:?}");
    let boxed: Vec<&str> = rows_for_kind("box").iter().map(|r| r.path).collect();
    assert_eq!(boxed[..4], ["name", "id", "children", "layout"]);
    assert!(rows_for_kind("unknown").is_empty());
}

fn view(elements: Vec<Element>) -> View {
    View {
        background: Some(gradient()),
        elements,
        viewbox: Some([1920.0, 1080.0]),
        vars: [("tab".to_string(), VarValue::Integer(0))].into(),
        unread: Default::default(),
    }
}

fn region() -> Option<Region> {
    Some(Region { side: Some(Side::Left), width: Some(200.0), height: Some(40.0), overlay: Some(true), open: None })
}

/// A region the player can open and close.
fn closable_region() -> Option<Region> {
    region().map(|r| Region { open: Some(false), ..r })
}

fn state_look() -> Option<StateLook> {
    Some(StateLook { fill: Some(gradient()), text: Some(color()), border: Some(color()) })
}

fn selection_border() -> Option<SelectionBorder> {
    Some(SelectionBorder { color: Some(color()), width: 2.0 })
}

fn control_look() -> ControlLook {
    ControlLook {
        height: Some(30.0),
        width: Some(90.0),
        padding: Some(Sides::new([1.0, 2.0, 3.0, 4.0])),
        corner_radius: Some(Corners::new([1.0, 2.0, 3.0, 4.0])),
        gap: Some(4.0),
        icon: Some(false),
        marker: Some(Side::Left),
        normal: state_look(),
        hover: state_look(),
        pressed: state_look(),
        disabled: state_look(),
        selected: state_look(),
        thumb: Some(color()),
        thumb_hover: Some(color()),
        track: Some(color()),
        extra: toml::Table::new(),
        unread: Default::default(),
    }
}

fn desktop() -> DesktopStyle {
    DesktopStyle {
        background_image: true,
        background_image_details_only: true,
        background_image_opacity: Some(0.5),
        background_dim: 0.3,
        background_dim_color: Some(color()),
        background_image_masks: vec![Gradient {
            stops: vec![GradientStop::new(Color::WHITE, 0.0)],
            angle: Some(10.0),
            radial: Some([0.5, 0.5, 1.0, 1.0]),
            unread: Default::default(),
        }],
        background_image_layers: vec![gradient()],
        background_image_below_bar: true,
        background_picture_over_art: true,
        panel_opacity: 0.5,
        see_through_panels: true,
        control_radius: Some(3.0),
        window_radius: Some(3.0),
        cover_radius: Some(3.0),
        cover_gap: Some(3.0),
        cover_title: Some(CoverTitle::Overlay),
        tile_fill: Some(gradient()),
        caption_fill: Some(gradient()),
        list_fill: Some(gradient()),
        card_fill: Some(gradient()),
        card_border: selection_border(),
        card_radius: Some(3.0),
        rows: Some(RowStyle {
            selected_fill: Some(color()),
            selected_bar: selection_border(),
            selected_text: Some(color()),
            corner_radius: Some(Corners::all(3.0)),
            text: Some(color()),
            text_uninstalled: Some(color()),
        }),
        selection_border: selection_border(),
        hover_darken: Some(0.2),
        window_gradient: Some(gradient()),
        sidebar_fill: Some(gradient()),
        topbar_fill: Some(gradient()),
        details_fill: Some(gradient()),
        background_picture: Some(BackgroundPicture { path: "bg.png".into(), fit: Fit::Stretch, dim: 0.2 }),
        details_background_dim: Some(0.2),
        details_background_fade: Some(0.5),
        font_scale: Some(FontScale { normal: 1.1, small: 0.9, large: 1.2, larger: 1.5, largest: 2.0 }),
        frame: DesktopFrame {
            strip: region(),
            topbar: region(),
            explorer: closable_region(),
            filters: closable_region(),
            list: region(),
            panel: closable_region(),
            zoom_row: Some(false),
            separators: Some(Separators { color: Some(color()), width: Some(1.0) }),
            inset: Some(Inset {
                margin: Some(Sides::all(4.0)),
                corner_radius: Some(Corners::all(4.0)),
                border_color: Some(color()),
            }),
            unread: Default::default(),
        },
        controls: ControlLooks { looks: [("button".to_string(), control_look())].into(), unread: Default::default() },
        views: DesktopViews {
            parts: [(
                DeskPart::Topbar,
                DeskView::Ok(view(vec![Element::Slot { common: Common::default(), slot: "play".into() }])),
            )]
            .into(),
            unknown: toml::Table::new(),
        },
        unread: Default::default(),
    }
}

fn patches(id: &str) -> CollectionOverride {
    let patch: toml::Table = toml::from_str("pos = [0.1, 0.1]\ncolor = '#ffffff'").expect("a patch");
    let views = || [(id.to_string(), patch.clone())].into();
    CollectionOverride {
        collections: views(),
        games: views(),
        details: views(),
        home: views(),
        display_name: Some("Big".into()),
        extra: toml::Table::new(),
        unread: Default::default(),
    }
}

/// A theme with every section and every key of every section set, as full literals.
fn every_section() -> ThemeFile {
    let rect = || Element::Rect {
        common: Common { id: "r".into(), ..Common::default() },
        color: gradient(),
        border_color: None,
        border_width: Sides::default(),
        fill: None,
        track: None,
        shadow: None,
    };
    let palette = Palette {
        dark: false,
        background: Color::WHITE,
        surface: Color::WHITE,
        surface_alt: Color::WHITE,
        text: Color::WHITE,
        text_dim: Color::WHITE,
        accent: Color::WHITE,
        accent_text: Color::WHITE,
        selection: Color::WHITE,
        border: Color::WHITE,
        favorite: Color::WHITE,
        danger: Color::WHITE,
        extra: [
            ("glass".to_string(), PaletteValue::Color(Color::WHITE)),
            ("gap".to_string(), PaletteValue::Number(12.0)),
        ]
        .into(),
        unread: Default::default(),
    };
    // A scheme may change every colour of the palette, and its own names.
    let scheme_palette = table_of(&palette);
    ThemeFile {
        theme: ThemeMeta {
            format: crate::theme::model::FORMAT,
            name: "T".into(),
            author: "A".into(),
            version: "2.0.0".into(),
            description: "D".into(),
            origin: "playnite".into(),
            aspect: 1.6,
            controller_mode: false,
            start: "games".into(),
            id: "a.t.x".into(),
            summary: "S".into(),
            license: "L".into(),
            tags: vec!["dark".into()],
            previews: vec!["p.png".into()],
            made_with: "0.18.0".into(),
            needs: "0.18.0".into(),
            homepage: "https://h".into(),
            repository: "https://r".into(),
            port_of: "P".into(),
            permission: "ok".into(),
            unread: Default::default(),
        },
        palette,
        fonts: Fonts {
            regular: Some("r.ttf".into()),
            bold: Some("b.ttf".into()),
            title: Some("t.ttf".into()),
            extra: [("mono".to_string(), "m.ttf".to_string())].into(),
            unread: Default::default(),
        },
        collections: view(vec![rect()]),
        games: view(vec![rect()]),
        details: Some(view(vec![rect()])),
        home: Some(view(vec![rect()])),
        overrides: [("steam".to_string(), patches("r"))].into(),
        variants: [("Big".to_string(), patches("r"))].into(),
        aspects: [("4:3".to_string(), patches("r"))].into(),
        desktop: desktop(),
        sounds: [("scroll".to_string(), "s.ogg".to_string())].into(),
        music: vec!["music".into()],
        color_schemes: [(
            "night".to_string(),
            ColorScheme {
                label: "Night".into(),
                palette: scheme_palette,
                extra: toml::Table::new(),
                unread: Default::default(),
            },
        )]
        .into(),
        collection_art: [(
            "steam".to_string(),
            CollectionArt {
                card: Some("c.png".into()),
                hero: Some("h.png".into()),
                mark: Some("m.png".into()),
                device: Some("d.png".into()),
                extra: toml::Table::new(),
                unread: Default::default(),
            },
        )]
        .into(),
        backdrop: crate::theme::Backdrop {
            order: vec!["video".into(), "hero".into()],
            systems: [("steam".to_string(), vec!["banner".to_string()])].into(),
            extra: toml::Table::new(),
            unread: Default::default(),
        },
        unread: Default::default(),
    }
}

#[test]
fn every_section_has_one_row_per_key_and_no_more() {
    let file = every_section();
    let mut t = table_of(&file);
    let (have, want) = both(rows_for_file(), &t);
    // The writer sets `format` itself, so it is never in the model's own table.
    let have: Vec<String> = have.into_iter().chain(["theme.format".to_string()]).collect();
    assert_same("the theme file", &have, &want);
    assert_eq!(sections::THEME.len(), 20);
    assert_eq!(sections::DESKTOP.len(), 37);

    // A change for a layer holds keys of the element it changes.
    let base_rows = rows_for_kind("rect");
    for set in ["overrides", "variants", "aspects"] {
        let Some(toml::Value::Table(set)) = t.remove(set) else { panic!("{set} is written") };
        for patch in set.values().filter_map(toml::Value::as_table) {
            for view in ["collections", "games", "details", "home"] {
                let Some(toml::Value::Table(by_id)) = patch.get(view) else { panic!("{view} is written") };
                for keys in by_id.values().filter_map(toml::Value::as_table) {
                    assert!(keys.keys().all(|k| base_rows.iter().any(|r| r.path == k)), "{keys:?}");
                }
            }
        }
    }
}

/// The keys that had no control in the creator before the settings panel was generated.
#[test]
fn every_key_that_was_only_in_the_file_has_a_row() {
    let element: &[(&str, &[&str])] = &[
        (
            "",
            &[
                "id",
                "rotation_origin",
                "selected_radius",
                "selected_glow",
                "uninstalled_scrim",
                "caption_background",
                "action",
                "tooltip",
                "dock",
                "cell",
                "width",
                "height",
                "min",
                "max",
                "halign",
                "valign",
                "inherit_corners",
            ],
        ),
        ("image", &["fallback_style", "shadow"]),
        ("rect", &["shadow"]),
        ("carousel", &["wheel_origin", "wheel_align", "cross_offset", "items_around", "item_tint", "selected_margins"]),
        ("grid", &["tiles"]),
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
    for (kind, keys) in element {
        for key in *keys {
            let found = if kind.is_empty() {
                kinds::KINDS.iter().any(|k| rows_for_kind(k.key).iter().any(|r| r.path == *key))
            } else {
                rows_for_kind(kind).iter().any(|r| r.path == *key)
            };
            assert!(found, "{kind} {key} has no row");
            n += 1;
        }
    }
    assert!(common::TEXT_STYLE.iter().any(|r| r.path == "based_on"));
    assert!(common::TRANSITION.iter().any(|r| r.path == "replay"));
    n += 2;
    for key in ["origin", "controller_mode"] {
        assert!(sections::THEME.iter().any(|r| r.path == key));
        n += 1;
    }
    assert!(sections::PALETTE.iter().any(|r| r.path == "*"), "the palette's own names");
    n += 1;
    n += sections::DESKTOP.len();
    assert_eq!(n, 100);
}
