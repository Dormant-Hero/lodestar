use super::*;
use crate::theme::DeskPart;

const PAGE: &str = "[[desktop.views.page.elements]]\n";

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

#[test]
fn point_lengths_become_fractions_that_give_the_points_back() {
    let mut misses = 0;
    for height in (0..1000).map(|i| 1.0 + i as f32 * 1.37) {
        let s = points::unit(height);
        assert!(s >= height / 1.5 && s <= height * 1.5, "{height}: {s}");
        for pt in (4..=1600).map(|q| q as f32 * 0.25) {
            if pt / s * s != pt || height / s * s != height {
                misses += 1;
            }
        }
    }
    assert_eq!(misses, 0);
    for height in [3e38, f32::MAX, f32::INFINITY] {
        assert_eq!(points::unit(height), 2f32.powi(127), "the largest power of two an f32 holds");
    }
}

#[test]
fn a_placed_copy_fills_its_rect_with_its_lengths_as_fractions() {
    let src = format!(
        "{PAGE}type = \"text\"\nid = \"t\"\ntext = \"x\"\npos = [5, 6]\nsize = [7, 8]\norigin = [0.5, 0.5]\n\
         padding = [3, 4, 5, 6]\ncorner_radius = 9\nstyle = {{ font_size = 18 }}\n"
    );
    let file = ThemeFile::parse(&src).unwrap();
    let el = &file.desktop.views.get(DeskPart::Page).unwrap().elements[0];
    let placed = points::place(el, [300.3, 37.3], 1.0);
    let Element::Text { common, style, .. } = &placed else { panic!() };
    assert_eq!(common.origin, [0.0, 0.0]);
    assert_eq!([common.size[0] * 32.0, common.size[1] * 32.0], [300.3, 37.3]);
    assert_eq!(style.font_size.get() * 32.0, 18.0);
    assert_eq!(common.padding.as_ref().unwrap().to_array().map(|v| v * 32.0), [3.0, 4.0, 5.0, 6.0]);
    assert_eq!(common.radius().unwrap() * 32.0, 9.0);
    // Wherever the copy goes, its frame's side is exact and `pos` puts it at its place.
    for min in [pos2(10.0, 20.0), pos2(1234.567, 987.654_3), pos2(-3.3, 0.1), pos2(4095.9, 2047.99)] {
        for s in [1.0, 32.0, 256.0] {
            let (frame, pos) = points::frame(min, s);
            assert_eq!((frame.width(), frame.height()), (s, s), "{min:?} {s}");
            assert_eq!(frame.min + vec2(pos[0] * s, pos[1] * s), min, "{min:?} {s}");
        }
    }
}

/// Keys every element has, each number set and distinct.
const MAXIMAL_COMMON: &str = "id = \"m\"\nname = \"n\"\npos = [1, 2]\nsize = [3, 4]\norigin = [0.1, 0.2]\nz = 5\n\
    opacity = 0.6\nrotation = 7\nrotation_origin = [0.3, 0.4]\nblur = 9\npadding = [10, 11, 12, 13]\nfade_ms = 14\n\
    mask = [0.11, 0.12, 0.13, 0.14]\ncorner_radius = [15, 16, 17, 18]\nmargin = [19, 20, 21, 22]\n\
    selected_border_width = 23\nselected_radius = 24\nselected_glow = { color = \"#ffffff\", blur = 25 }\n\
    brightness = 0.5\nsaturation = 0.7\nwidth = 26\nheight = 27\nmin = [28, 29]\nmax = [30, 31]\n\
    cell = [1, 2, 3, 4]\n\
    transitions = { appear = { scale = 0.9, opacity = 0.5, translate = [0.15, 0.25], \
    duration_ms = 300, delay_ms = 40 } }\n";

const MAXIMAL_STYLE: &str = "{ font_size = 32, line_spacing = 1.5, letter_spacing = 0.1, \
    shadow = { color = \"#000000\", blur = 33, offset = [34, 35] } }";

/// Every key of each kind a desktop part takes, each number set and distinct.
fn maximal_elements() -> Vec<(&'static str, String)> {
    let shadow = "shadow = { color = \"#000000\", blur = 38, offset = [39, 40], spread = 41 }";
    [
        ("text", format!("text = \"x\"\nmax_lines = 3\nstyle = {MAXIMAL_STYLE}")),
        ("datetime", format!("value = \"1\"\nstyle = {MAXIMAL_STYLE}")),
        (
            "image",
            format!(
                "path = \"a.png\"\ntile = {{ size = [36, 37], anchor = [0.45, 0.55] }}\n{shadow}\n\
                 fallback_style = {{ font_size = 42, line_spacing = 1.2, letter_spacing = 0.2, \
                 shadow = {{ blur = 43, offset = [44, 45] }} }}"
            ),
        ),
        ("rect", format!("border_width = [46, 47, 48, 49]\n{shadow}")),
        ("rating", String::new()),
        ("badges", "badge_gap = [50, 51]\nlines = 2\nper_line = 3".to_string()),
        ("slot", "slot = \"play\"".to_string()),
    ]
    .into_iter()
    // A current file, so no older key's rule applies (a badges' `margin` was its `badge_gap`).
    .map(|(kind, keys)| {
        (kind, format!("[theme]\nformat = {}\n{PAGE}type = \"{kind}\"\n{MAXIMAL_COMMON}{keys}\n", crate::theme::FORMAT))
    })
    .collect()
}

/// Every number in `v` by its path, list indices left out (`padding`, `style.shadow.offset`).
fn numbers(v: &toml::Value, path: &str, out: &mut Vec<(String, f64)>) {
    match v {
        toml::Value::Integer(i) => out.push((path.to_string(), *i as f64)),
        toml::Value::Float(f) => out.push((path.to_string(), *f)),
        toml::Value::Array(a) => a.iter().for_each(|x| numbers(x, path, out)),
        toml::Value::Table(t) => {
            for (k, x) in t {
                numbers(x, &if path.is_empty() { k.clone() } else { format!("{path}.{k}") }, out);
            }
        }
        _ => {}
    }
}

#[test]
fn every_point_length_of_a_placed_leaf_is_converted() {
    // Lengths in points: they become fractions of the frame.
    const LENGTHS: &[&str] = &[
        "corner_radius",
        "blur",
        "padding",
        "margin",
        "selected_border_width",
        "selected_radius",
        "selected_glow.blur",
        "style.font_size",
        "style.shadow.blur",
        "style.shadow.offset",
        "fallback_style.font_size",
        "fallback_style.shadow.blur",
        "fallback_style.shadow.offset",
        "shadow.blur",
        "shadow.offset",
        "shadow.spread",
        "tile.size",
        "border_width",
        "badge_gap",
    ];
    // Numbers that aren't lengths in points, and why.
    const NOT_LENGTHS: &[&str] = &[
        "z",                             // paint order
        "opacity",                       // 0..1
        "brightness",                    // a colour shift
        "saturation",                    // a colour factor
        "rotation",                      // degrees
        "rotation_origin",               // a fraction of the element
        "mask",                          // fractions of the element
        "tile.anchor",                   // a fraction of the picture
        "fade_ms",                       // a time
        "max_lines",                     // a count
        "lines",                         // a count
        "per_line",                      // a count
        "cell",                          // track numbers
        "width",                         // read by the layout, which made the rect
        "height",                        // read by the layout
        "min",                           // read by the layout
        "max",                           // read by the layout
        "style.line_spacing",            // a multiplier
        "style.letter_spacing",          // a fraction of the font size
        "fallback_style.line_spacing",   // a multiplier
        "fallback_style.letter_spacing", // a fraction of the font size
        "transitions.appear.scale",      // desktop parts don't run transitions yet
        "transitions.appear.opacity",
        "transitions.appear.translate",
        "transitions.appear.duration_ms",
        "transitions.appear.delay_ms",
    ];
    // Set by the placing itself (`pos` where the copy is drawn).
    const PLACED: &[&str] = &["pos", "size", "origin"];
    let rect = r(0.0, 0.0, 200.0, 32.0);
    let k = 1.0 / points::unit(rect.height());
    let mut seen = std::collections::BTreeSet::new();
    for (kind, src) in maximal_elements() {
        let (file, notes) = ThemeFile::load(&src).unwrap();
        let later =
            |n: &crate::theme::Note| matches!(n.kind, crate::theme::model::notes::NoteKind::LaterVersion { .. });
        assert!(notes.iter().all(later), "{kind}: every key reads: {notes:?}");
        let el = &file.desktop.views.get(DeskPart::Page).expect(kind).elements[0];
        let placed = points::place(el, [rect.width(), rect.height()], 1.0);
        let (mut before, mut after) = (vec![], vec![]);
        numbers(&toml::Value::Table(el.to_table().unwrap()), "", &mut before);
        numbers(&toml::Value::Table(placed.to_table().unwrap()), "", &mut after);
        assert_eq!(before.len(), after.len(), "{kind}");
        for ((path, b), (path2, a)) in before.iter().zip(&after) {
            assert_eq!(path, path2);
            seen.insert(path.clone());
            if PLACED.contains(&path.as_str()) {
                continue;
            }
            if *a == f64::from(*b as f32 * k) && *a != *b {
                assert!(LENGTHS.contains(&path.as_str()), "{kind}: {path} was converted but isn't listed as a length");
            } else if a == b {
                assert!(NOT_LENGTHS.contains(&path.as_str()), "{kind}: {path} kept its points: list it, or convert it");
            } else {
                panic!("{kind}: {path} became {a} from {b}");
            }
        }
    }
    for listed in LENGTHS.iter().chain(NOT_LENGTHS).chain(PLACED) {
        assert!(seen.contains(*listed), "the maximal elements don't set {listed}");
    }
}
