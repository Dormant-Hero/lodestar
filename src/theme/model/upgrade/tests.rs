use super::*;
use crate::test_support::within;
use crate::theme::model::{Element, Ref, ThemeFile};

fn upgraded(src: &str) -> Table {
    let mut t: Table = toml::from_str(src).unwrap();
    upgrade(&mut t);
    t
}

fn ids(t: &Table, view: &str) -> Vec<String> {
    let mut out = vec![];
    fn walk(els: &[Value], out: &mut Vec<String>) {
        for e in els.iter().filter_map(Value::as_table) {
            out.push(e.get("id").and_then(Value::as_str).unwrap_or("-").to_string());
            if let Some(Value::Array(c)) = e.get("children") {
                walk(c, out);
            }
        }
    }
    walk(t[view]["elements"].as_array().unwrap(), &mut out);
    out
}

const NAMED: &str = r##"
[[games.elements]]
type = "image"
name = "Background"
[[games.elements]]
type = "text"
name = "Title"
[[games.elements]]
type = "stack"
name = "Facts"
[[games.elements.children]]
type = "text"
name = "Title"
[[games.elements]]
type = "text"
[[games.elements]]
type = "text"
name = "Title"
[[games.elements]]
type = "grid"
name = "List"
[[games.elements.item_elements]]
type = "text"
name = "Title"

[overrides.steam.games.Title]
style = { font_size = 0.08 }
[overrides.steam.games.Ghost]
opacity = 0.5
[variants.Big.games.List]
columns = 3
"##;

#[test]
fn named_elements_get_ids_free_in_their_scope() {
    let t = upgraded(NAMED);
    // The stack's child shares the view's scope; an unnamed element gets none.
    assert_eq!(ids(&t, "games"), ["background", "title", "facts", "title-2", "-", "title-3", "list"]);
    let item = &t["games"]["elements"][5]["item_elements"][0];
    assert_eq!(item["id"].as_str(), Some("title"), "an item template is a scope of its own");
}

#[test]
fn a_patch_by_name_reaches_the_same_elements_by_id() {
    let t = upgraded(NAMED);
    let steam = t["overrides"]["steam"]["games"].as_table().unwrap();
    // Master patched every top-level element called "Title": now one entry per id.
    let mut keys: Vec<&str> = steam.keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["Ghost", "title", "title-3"]);
    assert_eq!(steam["title"], steam["title-3"]);
    assert!(t["variants"]["Big"]["games"].as_table().unwrap().contains_key("list"));
}

#[test]
fn a_repeated_id_is_replaced_after_the_first() {
    let src = r##"
[[games.elements]]
type = "rect"
id = "bar"
name = "Bar"
[[games.elements]]
type = "rect"
id = "bar"
name = "Bar left"
"##;
    assert_eq!(ids(&upgraded(src), "games"), ["bar", "bar-left"]);
}

#[test]
fn upgrading_twice_changes_nothing_more() {
    let once = upgraded(NAMED);
    let mut twice = once.clone();
    upgrade(&mut twice);
    assert_eq!(once, twice);
}

#[test]
fn ids_stay_the_same_for_an_unchanged_file() {
    let a = ThemeFile::parse(NAMED).unwrap();
    let b = ThemeFile::parse(NAMED).unwrap();
    let ids = |f: &ThemeFile| f.games.elements.iter().map(|e| e.common().id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&a), ids(&b));
    // And the creator's save writes them, so they stay put from then on.
    let saved = ThemeFile::parse(&a.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(ids(&saved), ids(&a));
    assert!(matches!(&saved.games.elements[1], Element::Text { common, .. } if common.id == "title"));
}

#[test]
fn a_patch_by_name_goes_to_the_element_of_that_name_not_to_a_new_id() {
    // "Title" becomes `title` and "title" `title-2`: the patch named "title" reached the
    // second element and still does, whichever key is renamed first.
    let src = r##"
[[games.elements]]
type = "text"
name = "Title"
[[games.elements]]
type = "text"
name = "title"
[variants.Big.games.title]
opacity = 0.5
[variants.Small.games.Title]
opacity = 0.2
[variants.Small.games.title]
opacity = 0.7
"##;
    let t = upgraded(src);
    assert_eq!(ids(&t, "games"), ["title", "title-2"]);
    let big = t["variants"]["Big"]["games"].as_table().unwrap();
    assert_eq!(big.keys().collect::<Vec<_>>(), ["title-2"]);
    let small = &t["variants"]["Small"]["games"];
    assert_eq!(small["title"]["opacity"].as_float(), Some(0.2));
    assert_eq!(small["title-2"]["opacity"].as_float(), Some(0.7));
}

#[test]
fn a_patch_that_reached_nothing_still_reaches_nothing() {
    // `cover-art` named no element before, so the id "Cover Art" gets can't be that.
    let src = r##"
[[games.elements]]
type = "image"
name = "Cover Art"
[overrides.steam.games.cover-art]
opacity = 0.5
"##;
    let t = upgraded(src);
    assert_eq!(ids(&t, "games"), ["cover-art-2"]);
    assert!(t["overrides"]["steam"]["games"].as_table().unwrap().contains_key("cover-art"));
}

#[test]
fn a_marker_that_is_no_number_or_an_older_one_means_an_older_file() {
    for (src, want) in [
        ("[games]\n", true),
        ("[theme]\nname = \"T\"\n", true),
        ("[theme]\nformat = 1\n", true),
        ("[theme]\nformat = \"2\"\n", true),
        ("[theme]\nformat = 0\n", true),
        ("[theme]\nformat = 2\n", true),
        ("[theme]\nformat = 3\n", false),
        ("[theme]\nformat = 4\n", false),
    ] {
        assert_eq!(needed(&toml::from_str(src).unwrap()), want, "{src}");
    }
}

#[test]
fn the_controller_flag_is_controller_mode() {
    let theme = |src: &str| upgraded(src)["theme"].as_table().unwrap().clone();
    let t = theme("[theme]\ncontroller = false\n");
    assert_eq!((t.get("controller"), t["controller_mode"].as_bool()), (None, Some(false)));
    // Both in one table: the older key was written over the newer one.
    let t = theme("[theme]\ncontroller_mode = true\ncontroller = false\n");
    assert_eq!((t.get("controller"), t["controller_mode"].as_bool()), (None, Some(false)));
    let t = theme("[theme]\ncontroller_mode = false\n");
    assert_eq!(t["controller_mode"].as_bool(), Some(false));
}

#[test]
fn a_version_of_one_or_two_numbers_gets_three() {
    for (was, now) in
        [("1", "1.0.0"), ("1.2", "1.2.0"), ("1.2.3", "1.2.3"), ("v2 beta", "v2 beta"), ("", ""), ("1.", "1.")]
    {
        let t = upgraded(&format!("[theme]\nversion = {was:?}\n"));
        assert_eq!(t["theme"]["version"].as_str(), Some(now), "{was}");
    }
}

#[test]
fn older_sound_names_play_the_same_files() {
    let f = ThemeFile::parse(
        "[sounds]\nscroll = \"s.wav\"\nsystembrowse = \"c.wav\"\nquicksysselect = \"j.wav\"\njump = \"base.wav\"\n",
    )
    .unwrap();
    let names: Vec<(&str, &str)> = f.sounds.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(names, [("collection_browse", "c.wav"), ("jump", "j.wav"), ("scroll", "s.wav")]);
    use crate::media::audio::Sound;
    assert_eq!(Sound::from_key("collection_browse"), Some(Sound::CollectionBrowse));
    assert_eq!(Sound::from_key("jump"), Some(Sound::Jump));
}

#[test]
fn a_two_entry_padding_is_the_same_room_on_both_sides() {
    // On elements wherever they are, and on desktop control looks, which a format 2 build wrote
    // with two entries too.
    let src = r##"
[theme]
format = 2
[[games.elements]]
type = "text"
padding = [0.02, 0.01]
[[games.elements]]
type = "stack"
padding = 0.5
[[games.elements.children]]
type = "text"
padding = [1, 2]
[[games.elements]]
type = "grid"
[[games.elements.item_elements]]
type = "text"
padding = [3, 4]
[[desktop.views.page.elements]]
type = "box"
padding = [5, 6]
[desktop.controls.button]
padding = [10, 4]
[variants.Big.games.title]
padding = [7, 8]
"##;
    let t = upgraded(src);
    let pad = |v: &Value| v.get("padding").cloned().unwrap();
    let four = |a: f64, b: f64| Value::Array([a, b, a, b].map(Value::Float).to_vec());
    let ints = |a: i64, b: i64| Value::Array([a, b, a, b].map(Value::Integer).to_vec());
    let els = t["games"]["elements"].as_array().unwrap();
    assert_eq!(pad(&els[0]), four(0.02, 0.01));
    assert_eq!(pad(&els[1]), Value::Float(0.5));
    assert_eq!(pad(&els[1]["children"][0]), ints(1, 2));
    assert_eq!(pad(&els[2]["item_elements"][0]), ints(3, 4));
    assert_eq!(pad(&t["desktop"]["views"]["page"]["elements"][0]), ints(5, 6));
    assert_eq!(pad(&t["desktop"]["controls"]["button"]), ints(10, 4));
    // A patch is upgraded too, whether or not it reaches an element.
    assert_eq!(pad(&t["variants"]["Big"]["games"]["title"]), ints(7, 8));
    let f = ThemeFile::parse(src).unwrap();
    assert_eq!(f.games.elements[0].common().padding, Some(Box::new(crate::theme::model::Sides::symmetric(0.02, 0.01))));
    assert_eq!(f.desktop.controls.looks["button"].padding, Some(crate::theme::model::Sides::symmetric(10.0, 4.0)));
}

#[test]
fn radius_and_corner_radius_become_the_one_the_kind_drew() {
    for (kind, drew) in [
        ("image", 0.2),
        ("rect", 0.2),
        ("grid", 0.2),
        ("textlist", 0.2),
        ("stack", 0.2),
        ("carousel", 0.1),
        ("rows", 0.1),
        ("text", 0.1),
        ("datetime", 0.1),
        ("helpbar", 0.1),
    ] {
        let both = upgraded(&format!("[[games.elements]]\ntype = \"{kind}\"\nradius = 0.1\ncorner_radius = 0.2\n"));
        let e = &both["games"]["elements"][0];
        assert_eq!((e.get("radius"), e["corner_radius"].as_float()), (None, Some(drew)), "{kind}");
        let alone = upgraded(&format!("[[games.elements]]\ntype = \"{kind}\"\nradius = 0.3\n"));
        let e = alone["games"]["elements"][0].as_table().unwrap();
        assert_eq!((e.get("radius"), e["corner_radius"].as_float()), (None, Some(0.3)), "{kind}");
        // The current key alone is left as it is.
        let current = upgraded(&format!("[[games.elements]]\ntype = \"{kind}\"\ncorner_radius = 0.4\n"));
        assert_eq!(current["games"]["elements"][0]["corner_radius"].as_float(), Some(0.4), "{kind}");
    }
    // Chips left unset stay pills: the kind's default, not a radius of 0.
    let f = ThemeFile::parse("[[games.elements]]\ntype = \"text\"\nchips = true\n").unwrap();
    assert_eq!(f.games.elements[0].common().corner_radius, None);
}

#[test]
fn the_desktop_rows_radius_is_their_corner_radius() {
    let f = ThemeFile::parse("[desktop.rows]\nradius = 6\n").unwrap();
    let rows = f.desktop.rows.unwrap();
    assert_eq!(rows.corner_radius, Some(crate::theme::model::Corners::all(6.0)));
}

#[test]
fn the_text_lists_and_the_badges_margins_have_names_of_their_own() {
    let src = "[[games.elements]]\ntype = \"textlist\"\nmargin = 0.02\n\
               [[games.elements]]\ntype = \"badges\"\nmargin = [0.01, 0.02]\n\
               [[games.elements]]\ntype = \"text\"\nmargin = [0, 1, 0, 1]\n";
    let f = ThemeFile::parse(src).unwrap();
    match (&f.games.elements[0], &f.games.elements[1]) {
        (Element::TextList { item_padding, common: a, .. }, Element::Badges { badge_gap, common: b, .. }) => {
            assert_eq!((item_padding.get(), badge_gap.each_ref().map(Ref::get)), (0.02, [0.01, 0.02]));
            assert_eq!((&a.margin, &b.margin), (&None, &None));
        }
        e => panic!("{e:?}"),
    }
    assert!(f.games.elements[2].common().margin.is_some(), "an element's own margin stays");
}

#[test]
fn every_list_calls_the_card_behind_its_items_item_background() {
    let src = "[[games.elements]]\ntype = \"carousel\"\nitem_fill = \"#102030\"\n\
               [[games.elements]]\ntype = \"rows\"\nitem_background = \"#ffffff\"\nitem_fill = \"#203040\"\n\
               [[games.elements]]\ntype = \"grid\"\nitem_background = \"#304050\"\n";
    let f = ThemeFile::parse(src).unwrap();
    let card = |i: usize| f.games.elements[i].common().item_background.as_ref().map(|b| b.average().to_hex());
    assert_eq!([card(0), card(1), card(2)], ["#102030", "#203040", "#304050"].map(|c| Some(c.to_string())));
}

#[test]
fn a_cross_fade_in_seconds_is_written_in_milliseconds() {
    for (was, ms) in [("0.25", Some(250)), ("0.3337", Some(334)), ("1", Some(1000)), ("0", Some(0)), ("\"slow\"", None)]
    {
        let t = upgraded(&format!("[[games.elements]]\ntype = \"image\"\nfade = {was}\n"));
        let e = &t["games"]["elements"][0];
        assert_eq!(e.get("fade_ms").and_then(Value::as_integer), ms, "{was}");
        assert_eq!(e.get("fade").is_some(), ms.is_none(), "{was}");
    }
    // Both: the seconds were written over a base in milliseconds.
    let f = ThemeFile::parse("[[games.elements]]\ntype = \"image\"\nfade_ms = 900\nfade = 0.25\n").unwrap();
    assert_eq!(f.games.elements[0].common().fade_ms, Some(250));
    let f = ThemeFile::parse("[[games.elements]]\ntype = \"image\"\n").unwrap();
    assert_eq!(f.games.elements[0].common().fade_ms, None, "unset keeps the kind's default");
}

#[test]
fn every_older_spelling_of_an_easing_curve_has_one_name() {
    use crate::theme::model::Easing;
    for (was, now) in [
        ("ease_in", Easing::QuadIn),
        ("ease-in", Easing::QuadIn),
        ("quad_in", Easing::QuadIn),
        ("ease_out", Easing::QuadOut),
        ("ease-out", Easing::QuadOut),
        ("ease", Easing::QuadOut),
        ("quad_out", Easing::QuadOut),
        ("ease_in_out", Easing::QuadInOut),
        ("ease-in-out", Easing::QuadInOut),
        ("cubic-in", Easing::CubicIn),
        ("cubic_in", Easing::CubicIn),
        ("cubic-out", Easing::CubicOut),
        ("cubic-in-out", Easing::CubicInOut),
        ("cubic", Easing::CubicInOut),
        ("linear", Easing::Linear),
    ] {
        let src =
            format!("[[games.elements]]\ntype = \"grid\"\ntransitions = {{ focus = {{ easing = \"{was}\" }} }}\n");
        let f = ThemeFile::parse(&src).unwrap();
        let tr = f.games.elements[0].common().transitions.as_ref().expect(was);
        assert_eq!(tr.focus.as_ref().unwrap().easing, now, "{was}");
    }
    // In the current format an older spelling is a value that can't be read.
    let src = format!(
        "[theme]\nformat = {FORMAT}\n[[games.elements]]\ntype = \"grid\"\ntransitions = {{ focus = {{ easing = \"ease\" }} }}\n"
    );
    let f = ThemeFile::parse(&src).unwrap();
    let focus = f.games.elements[0].common().transitions.as_ref().and_then(|t| t.focus.as_ref()).expect("focus");
    assert!(focus.unread.contains("easing"));
}

#[test]
fn an_images_video_path_and_fallbacks_are_one_chain() {
    let chain = |src: &str| {
        let f = ThemeFile::parse(&format!("[[games.elements]]\ntype = \"image\"\n{src}")).unwrap();
        match &f.games.elements[0] {
            Element::Image { path, common, .. } => {
                assert!(common.extra.is_empty() && common.unread.is_empty(), "{src}");
                path.0.clone()
            }
            e => panic!("{e:?}"),
        }
    };
    assert_eq!(
        chain("path = \"bg.png\"\nfallbacks = [\"{art.banner}\", \"x.png\"]\nvideo = \"v.mp4\"\n"),
        ["video:v.mp4", "bg.png", "{art.banner}", "x.png"]
    );
    assert_eq!(chain("path = \"\"\nfallbacks = [\"{art.banner}\"]\n"), ["{art.banner}"]);
    assert_eq!(chain("video = \"v.mp4\"\n"), ["video:v.mp4"]);
    assert_eq!(chain("path = \"bg.png\"\n"), ["bg.png"]);
    // A chain the importer added to: its entries stand where `path` stands.
    assert_eq!(
        chain("path = [\"{art.hero}\", \"{art.cover}\"]\nfallbacks = [\"{art.banner}\"]\n"),
        ["{art.hero}", "{art.cover}", "{art.banner}"]
    );
    // Only images had these keys: a rect's are left to be named.
    let t = upgraded("[[games.elements]]\ntype = \"rect\"\nfallbacks = [\"x\"]\n");
    assert!(t["games"]["elements"][0].get("fallbacks").is_some());
}

#[test]
fn a_lists_item_picture_and_its_fallbacks_are_one_chain() {
    for kind in ["carousel", "grid", "rows"] {
        let src = format!(
            "[[games.elements]]\ntype = \"{kind}\"\nitem_image = \"{{art.cover}}\"\nitem_fallbacks = [\"{{art.hero}}\"]\n"
        );
        let t = upgraded(&src);
        let e = &t["games"]["elements"][0];
        assert_eq!(e["item_image"], toml::Value::try_from(["{art.cover}", "{art.hero}"]).unwrap(), "{kind}");
        assert!(e.get("item_fallbacks").is_none(), "{kind}");
    }
}

#[test]
fn wrap_and_scroll_are_one_overflow() {
    let text = |keys: &str| {
        let t = upgraded(&format!("[[games.elements]]\ntype = \"text\"\n{keys}"));
        t["games"]["elements"][0].as_table().unwrap().clone()
    };
    let overflow = |keys: &str| text(keys).get("overflow").and_then(Value::as_str).map(str::to_string);
    for (keys, want) in [
        ("wrap = true\n", Some("wrap")),
        ("wrap = true\nscroll = true\n", Some("scroll")),
        ("wrap = true\nscroll = false\n", Some("wrap")),
        ("wrap = false\nscroll = true\nmax_lines = 3\n", Some("wrap")),
        ("scroll = true\n", None),
        ("max_lines = 2\n", Some("wrap")),
        ("max_lines = 1\nwrap = false\n", None),
        ("wrap = false\n", None),
        ("scroll = false\n", None),
        // Written over a base's current key: the older keys decide.
        ("overflow = \"wrap\"\nwrap = false\n", Some("ellipsis")),
        ("overflow = \"ellipsis\"\nwrap = true\n", Some("wrap")),
        // The current keys alone are left as they are.
        ("overflow = \"clip\"\nmax_lines = 3\n", Some("clip")),
    ] {
        assert_eq!(overflow(keys).as_deref(), want, "{keys}");
        let t = text(keys);
        assert!(!t.contains_key("wrap") && !t.contains_key("scroll"), "{keys}: {t:?}");
    }
    assert_eq!(text("max_lines = 3\n")["max_lines"].as_integer(), Some(3));
    // A `scroll` table times a scrolling text: it stays.
    assert!(text("overflow = \"scroll\"\nscroll = { speed = 2 }\n")["scroll"].is_table());
}

#[test]
fn upper_case_text_is_case_upper() {
    use crate::theme::model::Case;
    let case = |src: &str| {
        let f = ThemeFile::parse(src).unwrap();
        match &f.games.elements[0] {
            Element::Text { style, common, .. } => {
                assert!(style.unread.is_empty() && common.unread.is_empty(), "{src}");
                style.case
            }
            Element::Rows { title_style, item_text_style, .. } => {
                assert_eq!(title_style.case, item_text_style.case);
                title_style.case
            }
            e => panic!("{e:?}"),
        }
    };
    let text = |style: &str| format!("[[games.elements]]\ntype = \"text\"\nstyle = {{ {style} }}\n");
    assert_eq!(case(&text("uppercase = true")), Case::Upper);
    assert_eq!(case(&text("uppercase = false")), Case::None);
    // Written over a base's case: the older key decides.
    assert_eq!(case(&text("case = \"upper\", uppercase = false")), Case::None);
    assert_eq!(case(&text("case = \"title\", uppercase = true")), Case::Upper);
    let rows = "[[games.elements]]\ntype = \"rows\"\ntitle_style = { uppercase = true }\nitem_text_style = { uppercase = true }\n";
    assert_eq!(case(rows), Case::Upper);
    let t = upgraded(&text("uppercase = false"));
    assert!(t["games"]["elements"][0]["style"].as_table().unwrap().is_empty(), "nothing left behind");
}

#[test]
fn a_rects_gradient_keys_are_its_color_brush() {
    use crate::theme::model::{Brush, Color, Gradient};
    let paint = |keys: &str| {
        let f = ThemeFile::parse(&format!("[[games.elements]]\ntype = \"rect\"\ncolor = \"#123456\"\n{keys}")).unwrap();
        match &f.games.elements[0] {
            Element::Rect { color, common, .. } => {
                assert!(common.extra.is_empty() && common.unread.is_empty(), "{keys}: {:?}", common.extra);
                color.clone()
            }
            e => panic!("{e:?}"),
        }
    };
    let (black, white) = (Color::BLACK, Color::WHITE);
    let two = |horizontal| Brush::Gradient(Gradient::two(black, white, horizontal));
    // Two colours along an axis: the cheaper drawing, as before.
    for (keys, want) in [
        ("gradient = [\"#000000\", \"#ffffff\"]", two(false)),
        ("gradient = [\"#000000\", \"#ffffff\"]\ngradient_horizontal = true", two(true)),
    ] {
        let got = paint(keys);
        assert_eq!(got, want, "{keys}");
        assert!(got.gradient().unwrap().two_colours().is_some(), "{keys}");
    }
    let angled = paint("gradient = [\"#000000\", \"#ffffff\"]\ngradient_angle = 45");
    assert_eq!(angled.gradient().unwrap().angle, Some(45.0));
    let stops = paint(
        "gradient = [\"#000000\", \"#ffffff\"]\ngradient_horizontal = true\n\
         gradient_stops = [[\"#ff0000\", 0.0], [\"#00ff00\", 0.5], [\"#0000ff\", 1.0]]",
    );
    let g = stops.gradient().unwrap();
    assert_eq!((g.stops.len(), g.angle), (3, Some(0.0)), "stops replace the two colours, along the same axis");
    let radial =
        paint("gradient_stops = [[\"#ffffff\", 0.0], [\"#000000\", 1.0]]\ngradient_radial = [0.5, 0.5, 0.5, 0.5]");
    assert!(radial.gradient().unwrap().radial.is_some() && radial.gradient().unwrap().two_colours().is_none());
    // No gradient: the colour stays.
    assert_eq!(paint("gradient_horizontal = true"), Brush::solid(Color::parse("#123456").unwrap()));
    // A progress bar drew its colour and no gradient.
    let f = ThemeFile::parse(
        "[[games.elements]]\ntype = \"rect\"\nfill = \"{game.achievementspercent}\"\ncolor = \"#123456\"\ngradient = [\"#000000\", \"#ffffff\"]\n",
    )
    .unwrap();
    assert!(
        matches!(&f.games.elements[0], Element::Rect { color: Brush::Solid(_), common, .. } if common.extra.is_empty())
    );
}

#[test]
fn an_images_gradient_is_its_overlay_and_a_tint_end_makes_a_tint_of_two() {
    use crate::theme::model::{Brush, Color, Gradient};
    let image = |keys: &str| {
        let f =
            ThemeFile::parse(&format!("[[games.elements]]\ntype = \"image\"\nmask = [0, 0, 0, 0.5]\n{keys}")).unwrap();
        match &f.games.elements[0] {
            Element::Image { tint, overlay, common, .. } => {
                assert!(common.extra.is_empty() && common.unread.is_empty(), "{keys}: {:?}", common.extra);
                (tint.clone(), overlay.clone())
            }
            e => panic!("{e:?}"),
        }
    };
    let (red, blue) = (Color::parse("#ff0000").unwrap(), Color::parse("#0000ff").unwrap());
    assert_eq!(
        image("gradient = [\"#ff0000\", \"#0000ff\"]").1,
        Some(Brush::Gradient(Gradient::two(red, blue, false)))
    );
    let (tint, overlay) = image("tint = \"#ff0000\"\ntint_end = \"#0000ff\"\ngradient_horizontal = true");
    let tint = tint.unwrap();
    assert_eq!(tint, Brush::Gradient(Gradient::two(red, blue, true)));
    assert_eq!((tint.first(), overlay), (red, None), "blurred or tiled, the first colour");
    // From white when there was no tint.
    let (tint, _) = image("tint_end = \"#0000ff\"");
    assert_eq!(tint.unwrap().gradient().unwrap().two_colours(), Some(([Color::WHITE, blue], false)));
    assert_eq!(image("tint = \"#ff0000\"").0, Some(Brush::solid(red)));
    // Other kinds never drew these keys.
    let t = upgraded(
        "[[games.elements]]\ntype = \"text\"\ngradient_stops = [[\"#000000\", 0]]\ngradient_horizontal = true\n",
    );
    assert_eq!(t["games"]["elements"][0].as_table().unwrap().len(), 1);
}

/// A theme as the creator of a format 2 build saved it: the older shapes under `format = 2`.
const SAVED_AS_FORMAT_2: &str = r##"[theme]
controller = false
format = 2
name = "Saved"
version = "1.0.0"

[sounds]
systembrowse = "s/browse.wav"

[desktop]
play_fill = "#ff8800"

[desktop.controls.button]
padding = [10, 4]

[[games.elements]]
type = "image"
id = "bg"
path = "{art.hero}"
fallbacks = ["{art.cover}"]
fade = 0.3
gradient = ["#00000000", "#000000c0"]
corner_radius = 0.01

[[games.elements]]
type = "text"
id = "title"
text = "{game.name}"
background = "#00000080"
padding = [0.01, 0.005]
radius = 0.008
wrap = true
style = { uppercase = true, shadow = "#000000" }

[[games.elements]]
type = "carousel"
id = "list"
item_image = "{art.cover}"
item_fallbacks = ["{art.banner}"]
item_fill = "#202020"
radius = 0.012
transitions = { focus = { scale = 1.1, easing = "ease_out" } }
"##;

/// The same theme written in the current format by hand.
fn written_as_format_3() -> String {
    format!(
        r##"[theme]
controller_mode = false
format = {FORMAT}
name = "Saved"
version = "1.0.0"

[sounds]
collection_browse = "s/browse.wav"

[desktop.controls.button]
padding = [10, 4, 10, 4]

[desktop.controls.play]
normal = {{ fill = "#ff8800" }}

[[games.elements]]
type = "image"
id = "bg"
path = ["{{art.hero}}", "{{art.cover}}"]
fade_ms = 300
overlay = {{ stops = [["#00000000", 0], ["#000000c0", 1]] }}
corner_radius = 0.01

[[games.elements]]
type = "text"
id = "title"
text = "{{game.name}}"
background = "#00000080"
padding = [0.01, 0.005, 0.01, 0.005]
corner_radius = 0.008
overflow = "wrap"
style = {{ case = "upper", shadow = "#000000" }}

[[games.elements]]
type = "carousel"
id = "list"
item_image = ["{{art.cover}}", "{{art.banner}}"]
item_background = "#202020"
corner_radius = 0.012
transitions = {{ focus = {{ scale = 1.1, easing = "quad_out" }} }}
"##
    )
}

#[test]
fn a_theme_a_format_2_build_saved_loads_as_the_same_theme_written_now() {
    let saved = ThemeFile::parse(SAVED_AS_FORMAT_2).unwrap();
    let now = ThemeFile::parse(&written_as_format_3()).unwrap();
    assert!(now.unread_sections().is_empty(), "{:?}", now.unread_sections());
    assert_eq!(saved, now);
}

#[test]
fn a_file_saved_as_format_2_is_upgraded_like_an_older_one() {
    // Format 2 was written over the older key shapes, so its files go through every rule.
    let loaded = crate::theme::model::load::upgraded(
        &toml::from_str("[theme]\nformat = 2\n[[games.elements]]\ntype = \"text\"\nname = \"Title\"\n").unwrap(),
    );
    assert_eq!(ids(&loaded, "games"), ["title"]);
    assert_eq!(loaded["theme"]["format"].as_integer(), Some(i64::from(FORMAT)));
}

#[test]
fn the_marker_decides_whether_the_loader_rewrites_a_file() {
    let loaded = |src: &str| crate::theme::model::load::upgraded(&toml::from_str(src).unwrap());
    // A 0.18 file names no format, so its elements are given ids and the patch that went by
    // name goes by id.
    let old = "[[games.elements]]\ntype = \"text\"\nname = \"Title\"\n[variants.Big.games.Title]\nopacity = 0.5\n";
    let t = loaded(old);
    assert_eq!(ids(&t, "games"), ["title"]);
    assert!(t["variants"]["Big"]["games"].as_table().unwrap().contains_key("title"));
    // So is a file that names an older format: the number decides, not whether it is there.
    let t = loaded(&format!("[theme]\nformat = 1\n{old}"));
    assert_eq!(ids(&t, "games"), ["title"]);
    assert!(t["variants"]["Big"]["games"].as_table().unwrap().contains_key("title"));
    // A file this build saved names the current format, so the id rule leaves it alone: a
    // repeated id stays as the file wrote it and the creator's Check page reports it.
    let current = format!(
        "[theme]\nformat = {FORMAT}\n[[games.elements]]\ntype = \"text\"\nid = \"title\"\n\
         [[games.elements]]\ntype = \"text\"\nid = \"title\"\n"
    );
    assert_eq!(ids(&loaded(&current), "games"), ["title", "title"]);
}

#[test]
fn a_file_of_same_named_elements_upgrades_without_stalling() {
    // What a stranger's theme can look like: one name on every part of a view. A search
    // restarting at `-2` each time took about 76 s for this file (2.2 MB, inside the 4 MB
    // the loader allows), on the UI thread, once per load and once per save.
    let mut src = String::new();
    for _ in 0..50_000 {
        src.push_str("[[games.elements]]\ntype = \"text\"\nname = \"Title\"\n");
    }
    let t = within(5, move || upgraded(&src));
    let ids = ids(&t, "games");
    assert_eq!(ids.first().map(String::as_str), Some("title"));
    assert_eq!(ids.last().map(String::as_str), Some("title-50000"));
}

#[test]
fn box_children_get_ids_in_their_screens_scope_unless_the_box_repeats() {
    let src = r##"
[[games.elements]]
type = "text"
name = "Chip"
[[games.elements]]
type = "box"
name = "Facts"
[[games.elements.children]]
type = "text"
name = "Chip"
[[games.elements]]
type = "box"
name = "Genres"
repeat = "{game.genres}"
[[games.elements.children]]
type = "text"
name = "Chip"
"##;
    assert_eq!(ids(&upgraded(src), "games"), ["chip", "facts", "chip-2", "genres", "chip"]);
}

#[test]
fn patches_by_a_name_many_elements_share_are_placed_only_within_a_budget() {
    // 1000 parts of one name and 1000 variants changing that name: 90 KB that, with every
    // patch placed on every part, are a million patches, gigabytes to hold, and a file of
    // 47 MB once saved, which the loader then refuses.
    let mut src = String::new();
    for _ in 0..1000 {
        src.push_str("[[games.elements]]\ntype = \"text\"\nname = \"title\"\n");
    }
    for i in 0..1000 {
        src.push_str(&format!("[variants.v{i}.games.title]\nopacity = 0.5\n"));
    }
    let (file, raw, took) = within(1, move || {
        let t0 = std::time::Instant::now();
        let raw = crate::theme::model::load::read_table(&src).unwrap();
        let file = ThemeFile::deserialize_table(&raw).unwrap();
        (file, raw, t0.elapsed())
    });
    // About 8 ms in a release build; placing every patch took 0.7 s.
    assert!(took < std::time::Duration::from_millis(300), "{took:?}");
    // Left by name, and no part took the name as its id, so they still reach nothing.
    assert!(file.variants.values().all(|v| v.games.len() == 1 && v.games.contains_key("title")));
    assert_eq!(file.games.elements[0].common().id, "title-2");
    let text = within(5, move || file.to_theme_toml(Some(&raw)).unwrap());
    assert!((text.len() as u64) < crate::theme::model::load::THEME_FILE_LIMIT, "{} bytes", text.len());
    assert_eq!(ThemeFile::parse(&text).unwrap().variants.len(), 1000);

    // Within the budget a patch by name still reaches every part of that name.
    let small = "[[games.elements]]\ntype = \"text\"\nname = \"title\"\n\
                 [[games.elements]]\ntype = \"text\"\nname = \"title\"\n\
                 [variants.Big.games.title]\nopacity = 0.5\n";
    let t = upgraded(small);
    let keys: Vec<&String> = t["variants"]["Big"]["games"].as_table().unwrap().keys().collect();
    assert_eq!(keys, ["title", "title-2"]);
}

#[test]
fn a_long_text_or_key_in_a_patch_by_name_counts_in_full() {
    // 300 parts of one name and one patch by that name holding 1 MB: a file of 1 MB, but 300 MB
    // with the patch placed on every part, and a save that size.
    let long = "x".repeat(1 << 20);
    let parts = "[[games.elements]]\ntype = \"text\"\nname = \"title\"\n".repeat(300);
    for patch in [format!("text = \"{long}\""), format!("\"{long}\" = 1")] {
        let src = format!("{parts}[variants.Big.games.title]\n{patch}\n");
        let (file, raw) = within(1, move || {
            let raw = crate::theme::model::load::read_table(&src).unwrap();
            (ThemeFile::deserialize_table(&raw).unwrap(), raw)
        });
        assert_eq!(file.variants["Big"].games.keys().collect::<Vec<_>>(), ["title"]);
        let text = within(1, move || file.to_theme_toml(Some(&raw)).unwrap());
        assert!((text.len() as u64) < crate::theme::model::load::THEME_FILE_LIMIT, "{} bytes", text.len());
    }
    // A control character is one byte held, but six in the file (`\u0001`): seven parts and a
    // patch of 140,000 of them are a file of 840 KB that would save at 5.9 MB.
    let escaped = "\\u0001".repeat(140_000);
    let parts = "[[games.elements]]\ntype = \"text\"\nname = \"title\"\n".repeat(7);
    for patch in [format!("text = \"{escaped}\""), format!("\"{escaped}\" = 1")] {
        let src = format!("{parts}[variants.Big.games.title]\n{patch}\n");
        let raw = crate::theme::model::load::read_table(&src).unwrap();
        let file = ThemeFile::deserialize_table(&raw).unwrap();
        assert_eq!(file.variants["Big"].games.keys().collect::<Vec<_>>(), ["title"]);
        let text = file.to_theme_toml(Some(&raw)).unwrap();
        assert!((text.len() as u64) < crate::theme::model::load::THEME_FILE_LIMIT, "{} bytes", text.len());
    }
}

/// Two elements and a screen shape's patches as a format 2 build's creator saved them: the
/// inspector stored what an edit changed in the element's older form.
const PATCHED_AS_FORMAT_2: &str = r##"[theme]
name = "P"
format = 2

[[collections.elements]]
type = "image"
name = "mark"
id = "mark"
pos = [0.05, 0.42]
size = [0.0, 0.15]
fade = 0.3
path = "{collection.art.mark}"

[[collections.elements]]
type = "text"
name = "count"
id = "count"
background = "#ffffff22"
padding = [0.014, 0.007]
radius = 0.02
style = { font = "medium", font_size = 0.022 }
text = "{collection.countlabel}"

[[collections.elements]]
type = "text"
name = "title"
id = "title"
wrap = true
style = { uppercase = true }

[aspects."16:10".collections]
count = { padding = [0.02, 0.01], radius = 0.03, style = { uppercase = true }, wrap = true }
mark = { fade = 0.6, fallbacks = ["{collection.art.logo}"], size = [0.0, 0.125] }
title = { wrap = false, style = { uppercase = false } }
"##;

#[test]
fn a_patch_is_upgraded_with_the_element_it_changes() {
    let (older, notes) = ThemeFile::load(PATCHED_AS_FORMAT_2).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    // The same three elements as they are drawn on a 16:10 screen, written now.
    let on_16_10 = ThemeFile::parse(&crate::test_support::current_theme(
        r##"
[[collections.elements]]
type = "image"
name = "mark"
id = "mark"
pos = [0.05, 0.42]
size = [0.0, 0.125]
fade_ms = 600
path = ["{collection.art.mark}", "{collection.art.logo}"]

[[collections.elements]]
type = "text"
name = "count"
id = "count"
background = "#ffffff22"
padding = [0.02, 0.01, 0.02, 0.01]
corner_radius = 0.03
style = { font = "medium", font_size = 0.022, case = "upper" }
overflow = "wrap"
text = "{collection.countlabel}"

[[collections.elements]]
type = "text"
name = "title"
id = "title"
"##,
    ))
    .unwrap();
    let view = crate::theme::ViewRef::Controller(crate::theme::ViewKind::Collections);
    let drawn = crate::theme::render::prepare_view_for(&older, view, None, None, Some("16:10")).unwrap();
    assert_eq!(drawn.view.elements, on_16_10.collections.elements);
}

#[test]
fn upgrading_many_patches_of_a_large_element_copies_a_bounded_amount() {
    // An element of a megabyte and a thousand patches of it: a file of 1 MB, but a gigabyte of
    // copies if every patch were upgraded with the element.
    let mut src = format!(
        "[[games.elements]]\ntype = \"image\"\nid = \"m\"\npath = \"base.png\"\nvisible_if = \"{}\"\n",
        "x".repeat(1 << 20)
    );
    for i in 0..1000 {
        src += &format!("[variants.v{i}.games.m]\npadding = [1, 2]\nfallbacks = [\"f.png\"]\n");
    }
    let t = within(5, move || upgraded(&src));
    let patch = |name: &str| t["variants"][name]["games"]["m"].clone();
    // The first patches are upgraded with the element, so their picture follows the element's.
    assert_eq!(patch("v0")["path"], Value::Array(vec!["base.png".into(), "f.png".into()]));
    // Past the bound a patch is upgraded on its own: the rules needing no element still run,
    // and the ones that read it (the picture chain) are left for its own `type` to say.
    assert_eq!(patch("v999")["padding"].as_array().map(Vec::len), Some(4));
    assert!(patch("v999").get("path").is_none(), "the element was copied past the bound");
}
