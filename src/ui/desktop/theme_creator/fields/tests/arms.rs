//! The keys and defaults of the hand-written settings panel, and which keys a state may change.

use super::model::{kind_rows, row_at};
use super::*;

/// The keys the hand-written settings panel wrote, per kind (inspector.rs at 9d05c00:
/// `kind_settings`, `list_look`, `place`, `transitions`, `condition`, `Ed::style`). The
/// generated panel must reach every one.
const STYLE: [&str; 9] =
    ["font", "font_size", "color", "align", "valign", "case", "letter_spacing", "line_spacing", "shadow"];
const PLACE: [&str; 21] = [
    "name",
    "visible",
    "pos",
    "size",
    "origin",
    "z",
    "margin",
    "shrink",
    "opacity",
    "rotation",
    "visible_if",
    "hidden_if",
    "transitions.appear.scale",
    "transitions.appear.opacity",
    "transitions.appear.translate",
    "transitions.appear.duration_ms",
    "transitions.appear.delay_ms",
    "transitions.appear.easing",
    "transitions.disappear.duration_ms",
    "transitions.focus.scale",
    "transitions.unfocus.scale",
];
const LIST_LOOK: [&str; 10] = [
    "item_fit",
    "corner_radius",
    "item_background",
    "item_caption",
    "item_subtext",
    "selected_border_width",
    "favorite_badge",
    "controller_badge",
    "brightness",
    "saturation",
];
pub(super) const ARM_PATHS: &[(&str, &[&str], &[&str])] = &[
    (
        "image",
        &[
            "path",
            "fit",
            "corner_radius",
            "tint",
            "tile",
            "blur",
            "brightness",
            "saturation",
            "mask",
            "fade_ms",
            "overlay",
            "placeholder",
            "fallback_text",
        ],
        &[],
    ),
    ("text", &["text", "overflow", "max_lines", "chips", "background", "padding", "corner_radius"], &["style"]),
    ("rect", &["color", "corner_radius", "border_color", "border_width", "fill", "track"], &[]),
    (
        "carousel",
        &[
            "orientation",
            "item_size",
            "visible_items",
            "selected_position",
            "item_align",
            "selected_scale",
            "unselected_opacity",
            "wheel_angle",
            "selected_border",
            "background",
            "item_image",
            "item_text",
        ],
        &["item_text_style"],
    ),
    (
        "grid",
        &[
            "columns",
            "item_aspect",
            "spacing",
            "selected_scale",
            "unselected_opacity",
            "selected_border",
            "corner_radius",
            "show_labels",
            "item_image",
            "item_text",
        ],
        &["item_text_style"],
    ),
    (
        "textlist",
        &[
            "item_text",
            "row_height",
            "item_padding",
            "selected_color",
            "selector_color",
            "selector_width",
            "corner_radius",
            "favorite_color",
            "selector_image",
        ],
        &["style"],
    ),
    (
        "rows",
        &[
            "rows",
            "max_rows",
            "row_items",
            "item_size",
            "spacing",
            "row_spacing",
            "selected_scale",
            "unselected_opacity",
            "selected_border",
            "title",
            "item_image",
        ],
        &["title_style"],
    ),
    ("rail", &["compact", "row_height", "current_color", "selector_color", "background", "entries"], &["style"]),
    ("rating", &["value", "color", "filled_path", "unfilled_path"], &[]),
    ("datetime", &["clock", "value", "format", "background"], &["style"]),
    ("badges", &["slots", "per_line", "align", "color"], &[]),
    ("stack", &["direction", "gap", "align", "justify", "background", "corner_radius", "padding"], &[]),
    ("helpbar", &["icon_color", "background", "buttons"], &["style"]),
];

/// Every key path the hand-written panel wrote for `kind`.
pub(in crate::ui::desktop::theme_creator) fn arm_paths(kind: &str) -> Vec<String> {
    let Some((_, own, styles)) = ARM_PATHS.iter().find(|(k, _, _)| *k == kind) else { return Vec::new() };
    let list = matches!(kind, "carousel" | "grid" | "rows");
    own.iter()
        .chain(&PLACE)
        .chain(if list { &LIST_LOOK[..] } else { &[] })
        .map(|k| k.to_string())
        .chain(styles.iter().flat_map(|s| STYLE.iter().map(move |k| format!("{s}.{k}"))))
        .collect()
}

#[test]
fn every_key_the_hand_written_panel_wrote_has_a_row_of_its_kind() {
    for (kind, _, _) in ARM_PATHS {
        let rows = kind_rows(kind);
        for path in arm_paths(kind) {
            let (found, _) = row_at(rows, &path).unwrap_or_else(|| panic!("{kind}: {path} has no row"));
            assert_eq!(found, path, "{kind}: {path} is reached as a row of its own");
        }
    }
}

/// The values the hand-written panel put in a key it switched on or left unset (its
/// `opt_*` defaults and `unwrap_or`s), as a file writes them; colours it took from the palette
/// are written as the palette names they came from.
const ARM_DEFAULTS: &[(&str, &str, &str)] = &[
    ("carousel", "item_fit", "contain"), // list_look: `item_fit.unwrap_or_default()`
    ("carousel", "item_background", "@surface_alt"), // list_look: `opt_brush(…, surface_alt)`
    ("carousel", "selected_border_width", "0.004"), // list_look: `opt_num_ref(…, 0.004, …)`
    ("carousel", "selected_border", "@selection"), // `opt_color(…, selection)`, also grid and rows
    ("carousel", "background", "@surface"),
    ("image", "tint", "#ffffff"),
    ("image", "mask", "none"),   // `mask.unwrap_or([0.0; 4])`
    ("image", "fade_ms", "300"), // `opt_num(…, 0.3 s)`
    ("image", "overlay", "{ stops = [[\"@background/00\", 0], [\"@background/e6\", 1]] }"),
    ("text", "max_lines", "2"),
    ("text", "background", "@surface/c8"),
    ("text", "padding", "none"), // `padding.map_or([0.0; 2])`
    ("text", "corner_radius", "0.01"),
    ("text", "style.font", "regular"),
    ("text", "style.shadow", "#0000008c"),
    ("rect", "border_color", "@border"),
    ("rect", "track", "@surface_alt"),
    ("textlist", "selected_color", "@accent_text"),
    ("textlist", "selector_color", "@accent"),
    ("textlist", "selector_width", "0.006"),
    ("textlist", "favorite_color", "@favorite"),
    ("rail", "current_color", "@accent"),
    ("rail", "selector_color", "@accent/3c"),
    ("rail", "background", "@surface"),
    ("datetime", "background", "@surface"),
    ("badges", "color", "#ffffff"),
    ("stack", "background", "@surface/c8"),
    ("helpbar", "icon_color", "@text"),
    ("helpbar", "background", "@surface"),
    ("text", "visible_if", "{art.logo}"), // condition: "When a value is there"
    ("text", "hidden_if", "{art.logo}"),
    ("text", "transitions.appear", "{ opacity = 0, duration_ms = 220, easing = \"cubic_out\" }"),
    ("carousel", "transitions.focus", "{ scale = 1.08, duration_ms = 220, easing = \"cubic_out\" }"),
    ("text", "transitions.appear.scale", "1.08"),
    ("text", "transitions.appear.translate", "[0, 0.03]"),
];

/// Defaults the generated rows give another value, and why.
const ARM_DEFAULTS_CHANGED: &[(&str, &str, &str, &str)] = &[
    (
        "carousel",
        "corner_radius",
        "0.012",
        "one switch-on value for every kind's corners (0.01, the text's), where lists used 0.012",
    ),
    ("text", "transitions.appear.opacity", "0", "switched on as 0.0, so a drag can set a fraction; 0 kept it whole"),
];

#[test]
fn every_default_the_hand_written_panel_used_is_a_rows_ghost_or_what_it_adds() {
    for (kind, path, value) in ARM_DEFAULTS {
        let (_, row) = row_at(kind_rows(kind), path).unwrap_or_else(|| panic!("{kind}: {path} has no row"));
        let shown = match row.ghost {
            Ghost::Drawn { value } => Some(value),
            Ghost::Absent(word) => Some(word),
            Ghost::Model | Ghost::TextSize => None,
        };
        assert!(
            shown == Some(*value) || row.adds == Some(*value),
            "{kind}: {path}: {value} is neither {shown:?} nor {:?}",
            row.adds
        );
    }
    for (kind, path, value, _why) in ARM_DEFAULTS_CHANGED {
        let (_, row) = row_at(kind_rows(kind), path).expect("a row");
        assert_ne!(row.adds, Some(*value));
    }
}

#[test]
fn a_state_may_change_how_an_element_looks_and_where_it_is_not_what_it_holds() {
    let over = |kind: &str, path: &str| row_at(kind_rows(kind), path).expect("a row").1.overridable;
    for (kind, path) in [
        ("rect", "color"),
        ("text", "text"),
        ("text", "style"),
        ("image", "path"),
        ("carousel", "selected_border"),
        ("carousel", "background"),
        ("grid", "item_background"),
        ("rows", "item_text_style"),
        ("text", "visible"),
        ("text", "pos"),
    ] {
        assert!(over(kind, path), "{kind}: {path}");
    }
    for (kind, path) in [
        ("text", "visible_if"),
        ("text", "hidden_if"),
        ("text", "transitions"),
        ("grid", "columns"),
        ("carousel", "orientation"),
        ("carousel", "visible_items"),
        ("carousel", "items_around"),
        ("stack", "children"),
        ("text", "id"),
    ] {
        assert!(!over(kind, path), "{kind}: {path}");
    }
    assert!(rows_for_file().iter().all(|r| !r.overridable));
    assert!(sections::DESKTOP.iter().all(|r| !r.overridable));
}
