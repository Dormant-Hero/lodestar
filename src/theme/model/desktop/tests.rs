use super::*;
use crate::theme::model::{BoxLayout, FORMAT, ThemeFile};

fn desk() -> String {
    format!("[theme]\nname = \"Desk\"\nformat = {FORMAT}\n{DESK}")
}

const DESK: &str = r##"
[desktop]
background_image = true

[desktop.frame]
strip = { side = "left", width = 44, overlay = false }
topbar = { height = 50, overlay = true }
panel = { side = "right", width = 350 }
zoom_row = true
separators = { color = "#ffffff1a", width = 1 }
inset = { margin = [4, 4, 4, 4], corner_radius = 8, border_color = "#00000000" }

[desktop.controls.button]
height = 30
padding = [10, 4, 10, 4]
corner_radius = 4
normal = { fill = "#2a2a2a", text = "#ffffff" }
hover = { fill = "#3a3a3a" }

[desktop.controls.scrollbar]
width = 8
thumb = "#ffffff40"
glimmer = "soon"

[desktop.views.page]

[[desktop.views.page.elements]]
type = "box"
id = "page"
layout = "grid"
row_sizes = ["auto", "*", { size = "*", min = 200, max = 600, share = "facts" }]
column_sizes = [120, "2*"]
gap = 8
background = "#00000080"
shadow = { color = "#00000088", blur = 18, offset = [0, 4] }
clip = true

[[desktop.views.page.elements.children]]
type = "scroll"
id = "body"
cell = [1, 0, 1, 2]
children = [
    { type = "text", id = "title", text = "{game.name}", halign = "stretch" },
    { type = "slot", id = "play", slot = "play", width = "auto" },
]

[[desktop.views.page.elements.children]]
type = "box"
id = "genres"
layout = "wrap"
repeat = "{game.genres}"
children = [
    { type = "text", id = "chip", text = "{each}", action = "filter:genre:{each}", tooltip = "Show {each} games" },
]

[desktop.views.tile]

[[desktop.views.tile.elements]]
type = "hologram"

[desktop.views.title_bar]
note = "a part of a newer Lodestar"
"##;

#[test]
fn every_desktop_key_reads_and_survives_a_save() {
    let t = ThemeFile::parse(&desk()).unwrap();
    let d = &t.desktop;
    assert!(d.background_image);
    assert_eq!(d.frame.strip.as_ref().and_then(|s| s.width), Some(44.0));
    assert_eq!(d.frame.topbar.as_ref().and_then(|s| s.overlay), Some(true));
    assert_eq!(d.controls.looks["button"].corner_radius, Some(Corners::all(4.0)));
    assert!(d.controls.looks["scrollbar"].extra.contains_key("glimmer"), "a newer key of a control is kept");
    let page = d.views.get(DeskPart::Page).expect("the page reads");
    let Element::Box { keys, children, .. } = &page.elements[0] else { panic!("{:?}", page.elements[0]) };
    assert_eq!(keys.layout, BoxLayout::Grid);
    assert_eq!(keys.row_sizes.len(), 3);
    assert!(matches!(&children[0], Element::Scroll { children, .. } if children.len() == 2));
    assert!(matches!(&children[1], Element::Box { keys, .. } if keys.repeat.as_deref() == Some("{game.genres}")));
    let back = ThemeFile::parse(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back, t);
}

/// `open = false` on a region is read and written back; a region without it gets no such key.
#[test]
fn a_region_that_starts_closed_is_read_and_written_back() {
    let src = format!(
        "[theme]\nformat = {FORMAT}\n\n[desktop.frame]\nexplorer = {{ width = 280, open = false }}\n\
         filters = {{ open = false }}\npanel = {{ side = \"right\" }}\nstrip = {{ open = false }}\n"
    );
    let t = ThemeFile::parse(&src).unwrap();
    let f = &t.desktop.frame;
    assert!(f.unread.is_empty());
    let open = |r: &Option<Region>| r.as_ref().map(|r| r.open);
    assert_eq!(
        [open(&f.explorer), open(&f.filters), open(&f.panel)],
        [Some(Some(false)), Some(Some(false)), Some(None)]
    );
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    let frame = back["desktop"]["frame"].as_table().unwrap();
    for region in ["explorer", "filters", "strip"] {
        assert_eq!(frame[region]["open"].as_bool(), Some(false), "{region}");
    }
    assert!(!frame["panel"].as_table().unwrap().contains_key("open"));
}

#[test]
fn a_broken_part_falls_back_alone_and_is_written_back_as_it_was() {
    let t = ThemeFile::parse(&desk()).unwrap();
    match &t.desktop.views.parts[&DeskPart::Tile] {
        DeskView::Broken { reason, .. } => assert!(reason.contains("hologram"), "{reason}"),
        v => panic!("{v:?}"),
    }
    assert!(t.desktop.views.get(DeskPart::Tile).is_none());
    assert!(t.desktop.views.get(DeskPart::Page).is_some(), "the other parts are used");
    let text = t.to_theme_toml(None).unwrap();
    let back: Table = toml::from_str(&text).unwrap();
    let views = &back["desktop"]["views"];
    assert_eq!(views["tile"]["elements"][0]["type"].as_str(), Some("hologram"));
    assert_eq!(views["title_bar"]["note"].as_str(), Some("a part of a newer Lodestar"));
}

#[test]
fn what_the_new_desktop_sections_couldnt_read_is_named_and_written_back() {
    let src = format!(
        "[theme]\nformat = {FORMAT}\n\n[desktop.frame]\nzoom_row = \"sometimes\"\n\n\
         [desktop.controls.button]\nheight = \"tall\"\n\n\
         [[desktop.views.row.elements]]\ntype = \"text\"\nmax_lines = \"two\"\n"
    );
    let t = ThemeFile::parse(&src).unwrap();
    let named: Vec<(String, Vec<&String>)> =
        t.unread_sections().into_iter().map(|(s, u)| (s, u.iter().map(|(k, _)| k).collect())).collect();
    assert!(named.contains(&("[desktop.frame]".to_string(), vec![&"zoom_row".to_string()])), "{named:?}");
    assert!(named.contains(&("[desktop.controls.button]".to_string(), vec![&"height".to_string()])), "{named:?}");
    // An element key it can't read makes the whole part fall back, so that one is named by its
    // part being unusable, and the part is written back as it was.
    assert!(t.desktop.views.get(DeskPart::Row).is_none());
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back["desktop"]["frame"]["zoom_row"].as_str(), Some("sometimes"));
    assert_eq!(back["desktop"]["controls"]["button"]["height"].as_str(), Some("tall"));
    assert_eq!(back["desktop"]["views"]["row"]["elements"][0]["max_lines"].as_str(), Some("two"));
}

#[test]
fn one_control_of_the_wrong_shape_costs_only_itself() {
    let src = format!("[theme]\nformat = {FORMAT}\n\n[desktop.controls]\nbutton = 3\nscrollbar = {{ width = 8 }}\n");
    let t = ThemeFile::parse(&src).unwrap();
    assert_eq!(t.desktop.controls.looks["scrollbar"].width, Some(8.0), "the other controls still read");
    assert!(t.desktop.unread.is_empty(), "the section itself read");
    let named = t.unread_sections();
    assert!(named.iter().any(|(s, u)| s == "[desktop.controls]" && u.contains("button")), "{named:?}");
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back["desktop"]["controls"]["button"].as_integer(), Some(3), "the entry is written back as it was");
    assert_eq!(back["desktop"]["controls"]["scrollbar"]["width"].as_float(), Some(8.0));

    // Giving the button a look in the creator replaces what couldn't be read.
    let mut t = ThemeFile::parse(&src).unwrap();
    t.desktop.controls.looks.insert("button".into(), ControlLook { height: Some(30.0), ..Default::default() });
    t.drop_edited_unread();
    let text = t.to_theme_toml(None).unwrap();
    assert!(!text.contains("button = 3") && text.contains("height = 30"), "{text}");

    // A value that isn't a table at all: nothing to salvage, so [desktop] keeps the whole key.
    let t = ThemeFile::parse(&format!("[theme]\nformat = {FORMAT}\n\n[desktop]\ncontrols = 5\n")).unwrap();
    assert!(t.desktop.unread.contains("controls"));
    assert!(t.desktop.controls.is_empty());
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back["desktop"]["controls"].as_integer(), Some(5));
}
#[test]
fn a_wrongly_typed_value_or_a_controller_kind_breaks_only_its_part() {
    for (part, reason) in [
        ("[[desktop.views.row.elements]]\ntype = \"text\"\nmax_lines = \"two\"\n", "max_lines"),
        ("[[desktop.views.row.elements]]\ntype = \"carousel\"\n", "carousel"),
        ("[desktop.views.row]\nviewbox = \"wide\"\n", "viewbox"),
    ] {
        let t = ThemeFile::parse(&format!("[theme]\nformat = {FORMAT}\n{part}")).unwrap();
        match &t.desktop.views.parts[&DeskPart::Row] {
            DeskView::Broken { reason: r, .. } => assert!(r.contains(reason), "{r}"),
            v => panic!("{v:?}"),
        }
    }
}

#[test]
fn a_key_a_parts_gradient_cant_read_is_named_and_the_part_is_drawn() {
    let part = "[[desktop.views.tile.elements]]\ntype = \"rect\"\nid = \"e\"\n\
                color = { stops = [[\"#000000\", 0.0], [\"#ffffff\", 1.0]], zzkey = 1 }\n";
    let (t, notes) = ThemeFile::load(&format!("[theme]\nformat = {FORMAT}\n{part}")).unwrap();
    assert!(matches!(&t.desktop.views.parts[&DeskPart::Tile], DeskView::Ok(_)));
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(keys, ["[desktop.views.tile] e.color.zzkey"]);
}

#[test]
fn boxes_stay_out_of_controller_screens_for_now() {
    let src = format!(
        "[theme]\nformat = {FORMAT}\n[[games.elements]]\ntype = \"box\"\nid = \"b\"\n[[games.elements]]\ntype = \"text\"\n"
    );
    let t = ThemeFile::parse(&src).unwrap();
    match &t.games.elements[0] {
        Element::Unknown { reason, raw, .. } => {
            assert!(reason.contains("controller screen"), "{reason}");
            assert_eq!(raw["id"].as_str(), Some("b"));
        }
        e => panic!("{e:?}"),
    }
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back["games"]["elements"][0]["type"].as_str(), Some("box"));
}

/// A box tree `depth` boxes deep, each box holding one text and the next box.
fn deep_page(depth: usize) -> String {
    let mut s = format!("[theme]\nformat = {FORMAT}\n");
    let mut path = String::from("desktop.views.page.elements");
    for d in 0..depth {
        s.push_str(&format!("\n[[{path}]]\ntype = \"box\"\nid = \"b{d}\"\n"));
        path.push_str(".children");
        s.push_str(&format!("\n[[{path}]]\ntype = \"text\"\nid = \"t{d}\"\ntext = \"level {d}\"\n"));
    }
    s
}

#[test]
fn a_twenty_deep_box_tree_round_trips() {
    let t = ThemeFile::parse(&deep_page(20)).unwrap();
    let mut depth = 0;
    let mut el = &t.desktop.views.get(DeskPart::Page).unwrap().elements[0];
    while let Element::Box { children, .. } = el {
        depth += 1;
        match children.iter().find(|c| matches!(c, Element::Box { .. })) {
            Some(next) => el = next,
            None => break,
        }
    }
    assert_eq!(depth, 20);
    let text = t.to_theme_toml(None).unwrap();
    assert_eq!(ThemeFile::parse(&text).unwrap(), t);
    // One header level per box.
    let deepest = text.lines().filter(|l| l.starts_with("[[")).map(|l| l.matches(".children").count()).max();
    assert_eq!(deepest, Some(19));
}

#[test]
fn a_page_the_size_of_a_rich_theme_stays_readable() {
    // About 300 nodes: 30 sections, each a box with a title row and a wrap of eight chips.
    let mut s =
        format!("[theme]\nformat = {FORMAT}\n\n[[desktop.views.page.elements]]\ntype = \"scroll\"\nid = \"page\"\n");
    for i in 0..30 {
        s.push_str(&format!(
            "\n[[desktop.views.page.elements.children]]\ntype = \"box\"\nid = \"section{i}\"\nlayout = \"stack\"\n"
        ));
        s.push_str(&format!(
            "\n[[desktop.views.page.elements.children.children]]\ntype = \"text\"\nid = \"head{i}\"\ntext = \"Section {i}\"\n"
        ));
        s.push_str(&format!("\n[[desktop.views.page.elements.children.children]]\ntype = \"box\"\nid = \"chips{i}\"\nlayout = \"wrap\"\nchildren = [\n"));
        for c in 0..8 {
            s.push_str(&format!("    {{ type = \"text\", id = \"c{i}-{c}\", text = \"{{game.name}} {c}\" }},\n"));
        }
        s.push_str("]\n");
    }
    let t = ThemeFile::parse(&s).unwrap();
    let mut nodes = 0;
    t.desktop.views.get(DeskPart::Page).unwrap().elements[0].for_each_nested(&mut |_| nodes += 1);
    assert_eq!(nodes, 1 + 30 * 11);
    let text = t.to_theme_toml(None).unwrap();
    assert_eq!(ThemeFile::parse(&text).unwrap(), t);
    let deepest = text.lines().filter(|l| l.starts_with("[[")).map(|l| l.matches('.').count()).max().unwrap_or(0);
    eprintln!(
        "rich page: {nodes} nodes, {} bytes, {} lines, deepest header {deepest} parts",
        text.len(),
        text.lines().count()
    );
    assert!(deepest <= 6, "{deepest}");
}

#[test]
fn view_refs_tell_game_pages_apart() {
    assert!(ViewRef::Controller(ViewKind::Details).is_game_page());
    assert!(ViewRef::Desktop(DeskPart::Panel).is_game_page());
    assert!(!ViewRef::Desktop(DeskPart::Tile).is_game_page());
    let t = ThemeFile::parse(&desk()).unwrap();
    assert!(t.view_ref(ViewRef::Desktop(DeskPart::Page)).is_some());
    assert!(t.view_ref(ViewRef::Desktop(DeskPart::Tile)).is_none());
    assert!(t.view_ref(ViewKind::Games.into()).is_some());
}
