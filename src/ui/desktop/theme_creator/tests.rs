use super::doc::Doc;
use super::files::{self, Asset, Template};
use super::geom::{self, Handle, Snap};
use super::ops::{self, ElPath, Kind, Layer};
use super::validate::{self, Level};
use crate::emulation::zipread::tests::write_zip;
use crate::test_support::current_theme;
use crate::theme::*;
use egui::{Rect, pos2, vec2};

fn themes_dir() -> crate::theme::TempThemes {
    crate::theme::TempThemes::new()
}

#[test]
fn every_builtin_theme_duplicated_and_saved_reads_back_the_same() {
    let dir = themes_dir();
    for (key, src) in builtin::SOURCES {
        let k = files::create(dir.path(), &Template::Builtin(key.into()), &format!("Copy of {key}"), "Me").unwrap();
        let doc = Doc::open(&k, dir.path().join(&k)).unwrap();
        // The copy is the built-in with new details.
        let mut expect = ThemeFile::parse(src).unwrap();
        expect.theme = doc.file.theme.clone();
        assert_eq!(doc.file, expect, "{key}");
        assert_eq!(doc.file.theme.name, format!("Copy of {key}"));
        assert_eq!(doc.file.theme.author, "Me");
        // Opening and saving without changes: the same theme.
        let text = doc.text().unwrap();
        files::save(doc.dir(), &text).unwrap();
        let again = Doc::open(&k, dir.path().join(&k)).unwrap();
        assert_eq!(again.file, doc.file, "{key}");
        assert!(!again.dirty());
    }
    // Built-ins are never changed (they are embedded): a second copy is a new folder.
    let a = files::create(dir.path(), &Template::Builtin("Lodestar".into()), "Same", "").unwrap();
    let b = files::create(dir.path(), &Template::Builtin("Lodestar".into()), "Same", "").unwrap();
    assert_ne!(a, b);
    // A name like a built-in's gets another folder name.
    assert_ne!(files::free_key(dir.path(), "Lodestar"), "Lodestar");
}

#[test]
fn a_user_theme_is_copied_with_its_files_but_not_its_download_record() {
    let dir = themes_dir();
    let src = dir.path().join("orig");
    std::fs::create_dir_all(src.join("pictures")).unwrap();
    std::fs::write(src.join("theme.toml"), "[theme]\nname = \"Orig\"\n[games]\n").unwrap();
    std::fs::write(src.join("pictures/bg.png"), b"png").unwrap();
    std::fs::write(src.join(crate::theme::catalog::RECORD), "index = 1").unwrap();
    std::fs::write(src.join("playnite-options.toml"), "x").unwrap();
    std::fs::write(src.join("playnite-import.toml"), "playnite_id = \"Orig_1\"\n").unwrap();
    crate::test_support::write_file(&src.join("playnite-source/theme.yaml"), b"Name: Orig\n");
    let k = files::create(dir.path(), &Template::Folder(src.clone()), "Mine", "").unwrap();
    let new = dir.path().join(&k);
    assert!(new.join("pictures/bg.png").is_file());
    for name in ["install.toml", "playnite-options.toml", "playnite-import.toml", "playnite-source"] {
        assert!(!new.join(name).exists(), "{name}");
    }
    let t = ThemeFile::parse(&std::fs::read_to_string(new.join("theme.toml")).unwrap()).unwrap();
    assert_eq!((t.theme.name.as_str(), t.theme.origin.as_str()), ("Mine", "lodestar"));
    // The original is untouched.
    assert!(std::fs::read_to_string(src.join("theme.toml")).unwrap().contains("Orig"));
}

#[test]
fn a_theme_too_large_to_open_again_is_never_written() {
    // Under the load limit, but its patch by name placed on both parts takes it over: copied
    // or saved, the theme would be one Lodestar can't open.
    let dir = themes_dir();
    let src = dir.path().join("shared");
    std::fs::create_dir_all(&src).unwrap();
    // Each text is under the longest one a theme may hold.
    let notes = format!("[[games.elements]]\ntype = \"text\"\ntext = \"{}\"\n", "x".repeat(60_000)).repeat(50);
    let patch: String = (0..17).map(|i| format!("k{i} = \"{}\"\n", "y".repeat(60_000))).collect();
    let text = format!(
        "[theme]\nname = \"Shared\"\n{notes}{}[variants.Big.games.title]\n{patch}",
        "[[games.elements]]\ntype = \"text\"\nname = \"title\"\n".repeat(2),
    );
    assert!((text.len() as u64) < crate::theme::load::THEME_FILE_LIMIT);
    std::fs::write(src.join("theme.toml"), &text).unwrap();
    let e = files::create(dir.path(), &Template::Folder(src.clone()), "Mine", "").unwrap_err();
    assert!(format!("{e:#}").contains("too large for Lodestar to open"), "{e:#}");
    let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["shared"]);
    let doc = Doc::open("shared", src.clone()).unwrap();
    assert!(files::save(doc.dir(), &doc.text().unwrap()).is_err());
    assert_eq!(std::fs::read_to_string(src.join("theme.toml")).unwrap(), text);
}

#[test]
fn a_save_just_over_the_limit_says_it_is_more_than_the_most() {
    let dir = themes_dir();
    let e = files::save(dir.path(), &"x".repeat(4_194_305)).unwrap_err().to_string();
    assert!(e.contains("would be more than 4.0 MB") && e.contains("the most is 4.0 MB"), "{e}");
    let e = files::save(dir.path(), &"x".repeat(5 << 20)).unwrap_err().to_string();
    assert!(e.contains("would be 5.0 MB"), "{e}");
}

#[test]
fn a_value_that_cant_be_read_is_a_note_and_on_the_check_page() {
    let d = Doc::new(
        "t".into(),
        "/tmp/nowhere".into(),
        "[[games.elements]]\ntype = \"stack\"\nid = \"row\"\ngap = \"wide\"\n",
    )
    .unwrap();
    assert_eq!(d.file.notes().iter().map(|n| n.key.as_str()).collect::<Vec<_>>(), ["[games] row.gap"]);
    let found = validate::check(&d.file, None);
    assert_eq!(found.iter().filter(|f| f.text.contains("“gap” can't be read")).count(), 1, "{found:?}");
    let d = Doc::new(
        "t".into(),
        "/tmp/nowhere".into(),
        "[[games.elements]]\ntype = \"grid\"\nid = \"g\"\ncolumns = \"fit\"\n",
    )
    .unwrap();
    let found = validate::check(&d.file, None);
    assert!(
        found.iter().any(|f| f.text.starts_with("[games] g.columns: kept in the file, and drawn by a later version")),
        "{found:?}"
    );
}

#[test]
fn a_value_a_text_style_cant_read_is_on_the_check_page_with_its_element() {
    let src = "[[games.elements]]\ntype = \"stack\"\nid = \"s\"\n\
               [[games.elements.children]]\ntype = \"text\"\nid = \"t\"\nstyle = { font_size = \"big\" }\n\
               [[games.elements]]\ntype = \"grid\"\nid = \"g\"\nitem_text_style = { shadow = { spread = 0.01 } }\n";
    let d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    let found = validate::check_doc(&d);
    let line = |key: &str| found.iter().find(|f| f.text.contains(&format!("“{key}” can't be read")));
    let size = line("style.font_size").unwrap_or_else(|| panic!("{found:#?}"));
    assert_eq!(size.level, Level::Warning);
    assert_eq!(size.at, Some((ViewKind::Games, ElPath::top(0).child(ops::Nest::Children, 0))));
    let spread = line("item_text_style.shadow").unwrap_or_else(|| panic!("{found:#?}"));
    assert!(spread.text.contains("no spread"), "{}", spread.text);
    assert_eq!(spread.at, Some((ViewKind::Games, ElPath::top(1))));
}

#[test]
fn the_check_page_says_why_a_desktop_part_cant_be_used() {
    let src = "[[desktop.views.tile.elements]]\ntype = \"rect\"\nopacity = \"x\"\n";
    let d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    let found = validate::check_doc(&d);
    let line = found.iter().find(|f| f.text.starts_with("[desktop.views.tile] can't be read (“opacity” on a rect"));
    assert_eq!(line.map(|f| f.level), Some(Level::Warning), "{found:#?}");
}

#[test]
fn the_check_page_lists_what_a_desktop_parts_element_cant_read_or_use() {
    let src = "[[desktop.views.topbar.elements]]\ntype = \"text\"\nid = \"t\"\ntext = \"x\"\n\
               style = { color = 9 }\nbogus = 1\n";
    let d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    let found = validate::check_doc(&d);
    let level = |start: &str| found.iter().find(|f| f.text.starts_with(start)).map(|f| f.level);
    assert_eq!(level("[desktop.views.topbar] t: “style.color” can't be read ("), Some(Level::Warning), "{found:#?}");
    assert_eq!(level("[desktop.views.topbar] t has settings Lodestar doesn't use: bogus"), Some(Level::Note));
}

#[test]
fn undo_and_redo_step_through_changes_and_typing_is_one_step() {
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), "[theme]\nname = \"A\"\n").unwrap();
    assert!(!d.change("nothing", |_| {}));
    assert_eq!(d.undo_label(), None);
    d.change("Rename", |f| f.theme.name = "B".into());
    // Typing in one field: several changes, one step.
    for s in ["C", "Co", "Col"] {
        d.change_merged("field", "Type", |f| f.theme.author = s.into());
    }
    assert_eq!(d.file.theme.author, "Col");
    assert!(d.dirty());
    assert!(d.undo());
    assert_eq!((d.file.theme.name.as_str(), d.file.theme.author.as_str()), ("B", ""));
    assert!(d.undo());
    assert_eq!(d.file.theme.name, "A");
    assert!(!d.undo());
    assert!(!d.dirty());
    assert!(d.redo());
    assert!(d.redo());
    assert_eq!(d.file.theme.author, "Col");
    assert!(!d.redo());
    // A new change after an undo drops the redo steps.
    d.undo();
    d.change("Other", |f| f.theme.version = "2".into());
    assert!(!d.redo());
    // After `break_merge` the same tag starts a new step (a second drag).
    d.change_merged("drag", "Move", |f| f.theme.aspect = 1.0);
    d.break_merge();
    d.change_merged("drag", "Move", |f| f.theme.aspect = 2.0);
    d.undo();
    assert_eq!(d.file.theme.aspect, 1.0);
}

#[test]
fn dragging_snaps_edges_and_centres_and_shows_guides() {
    let start = Rect::from_min_size(pos2(0.1, 0.1), vec2(0.2, 0.1));
    let snap = Snap::new(&[Rect::from_min_size(pos2(0.6, 0.6), vec2(0.1, 0.1))], vec2(0.01, 0.01));
    // Moved so its centre lands 0.004 from the screen centre: it snaps there.
    let (r, g) = geom::drag(start, Handle::Move, vec2(0.304, 0.0), Some(&snap));
    assert!((r.center().x - 0.5).abs() < 1e-6, "{r:?}");
    assert_eq!(g.xs, vec![0.5]);
    // Free: exactly where the pointer put it.
    let (r, g) = geom::drag(start, Handle::Move, vec2(0.304, 0.0), None);
    assert!((r.center().x - 0.504).abs() < 1e-6);
    assert!(g.xs.is_empty());
    // Left edge to another element's left edge.
    let (r, g) = geom::drag(start, Handle::Move, vec2(0.495, 0.0), Some(&snap));
    assert!((r.left() - 0.6).abs() < 1e-6, "{r:?}");
    assert_eq!(g.xs, vec![0.6]);
    // Resizing moves only the dragged edges, snaps them, and never turns the box inside out.
    let (r, _) = geom::drag(start, Handle::SE, vec2(0.1, 0.05), None);
    assert_eq!(r.min, start.min);
    assert!((r.max.x - 0.4).abs() < 1e-6 && (r.max.y - 0.25).abs() < 1e-6, "{r:?}");
    let (r, g) = geom::drag(start, Handle::E, vec2(0.198, 0.0), Some(&snap));
    assert!((r.right() - 0.5).abs() < 1e-6, "{r:?}");
    assert_eq!(g.xs, vec![0.5]);
    let (r, _) = geom::drag(start, Handle::W, vec2(0.5, 0.0), None);
    assert!(r.width() >= geom::MIN_SIZE - 1e-6 && r.right() == start.right());
    let (r, _) = geom::drag(start, Handle::N, vec2(0.0, -0.05), None);
    assert!((r.top() - 0.05).abs() < 1e-6 && r.bottom() == start.bottom());
}

#[test]
fn boxes_follow_the_anchor_and_automatic_sizes() {
    let mut c = Common { pos: [0.5, 0.5], size: [0.2, 0.1], origin: [0.5, 0.5], ..Default::default() };
    let b = geom::element_box(&c, vec2(0.0, 0.0), true);
    assert!((b.min.x - 0.4).abs() < 1e-6 && (b.min.y - 0.45).abs() < 1e-6);
    // Write a moved box back: the anchor point lands at the new position.
    geom::apply_box(&mut c, Rect::from_min_size(pos2(0.1, 0.2), vec2(0.3, 0.2)), [true, true]);
    assert_eq!(c.pos, [0.25, 0.3]);
    assert_eq!(c.size, [0.3, 0.2]);
    // An automatic height stays automatic when only moved; a picture keeps its aspect.
    let mut t = Common { pos: [0.0, 0.0], size: [0.4, 0.0], ..Default::default() };
    let b = geom::element_box(&t, vec2(0.2, 0.1), true);
    assert!((b.height() - 0.2).abs() < 1e-6);
    geom::apply_box(&mut t, b.translate(vec2(0.1, 0.0)), [false, false]);
    assert_eq!(t.size, [0.4, 0.0]);
    assert_eq!(t.pos, [0.1, 0.0]);
    // Resizing that side makes it fixed.
    geom::apply_box(&mut t, Rect::from_min_size(pos2(0.1, 0.0), vec2(0.4, 0.3)), [false, true]);
    assert_eq!(t.size, [0.4, 0.3]);
    // Values are tidy.
    geom::nudge(&mut t, vec2(0.0010001, 0.0));
    assert_eq!(t.pos[0], 0.101);
}

#[test]
fn every_kind_of_element_starts_valid_and_survives_a_save() {
    let pal = Palette::default();
    let mut f = ThemeFile::default();
    for (_, kinds) in Kind::GROUPS {
        for k in kinds.iter().copied() {
            for view in [ViewKind::Collections, ViewKind::Games] {
                let v = if view == ViewKind::Games { &mut f.games } else { &mut f.collections };
                let name = ops::unique_name(&v.elements, k.base_name());
                v.elements.push(ops::new_element(k, view, &pal, name));
            }
        }
    }
    let text = f.to_theme_toml(None).unwrap();
    assert_eq!(ThemeFile::parse(&text).unwrap(), f);
    // Names are unique, also counting the parts inside stacks.
    let mut names = std::collections::HashSet::new();
    for e in &f.games.elements {
        e.for_each_nested(&mut |x| assert!(names.insert(x.common().name.clone()), "{}", x.common().name));
    }
    // A fresh theme with a list on both screens has no problems.
    let found = validate::check(&f, None);
    assert!(found.iter().all(|x| x.level != Level::Problem), "{found:?}");
}

#[test]
fn reordering_changes_only_the_moved_element() {
    let el = |name: &str, z: f32| Element::Rect {
        common: Common { name: name.into(), z, ..Default::default() },
        color: Brush::solid(Color::BLACK),
        border_color: None,
        border_width: Sides::default(),
        fill: None,
        track: None,
        shadow: None,
    };
    let names =
        |els: &[Element]| ops::draw_order(els).into_iter().map(|i| els[i].common().name.clone()).collect::<Vec<_>>();
    let mut els = vec![el("bg", 0.0), el("a", 1.0), el("b", 1.0), el("top", 5.0)];
    assert_eq!(names(&els), ["bg", "a", "b", "top"]);
    // "top" to the back.
    let at = ops::move_in_draw_order(&mut els, 3, 0);
    assert_eq!(names(&els), ["top", "bg", "a", "b"]);
    assert_eq!(els[at].common().name, "top");
    // "bg" (now second) to the front.
    let i = els.iter().position(|e| e.common().name == "bg").unwrap();
    ops::move_in_draw_order(&mut els, i, 3);
    assert_eq!(names(&els), ["top", "a", "b", "bg"]);
    // Between two of the same z.
    let i = els.iter().position(|e| e.common().name == "bg").unwrap();
    ops::move_in_draw_order(&mut els, i, 2);
    assert_eq!(names(&els), ["top", "a", "bg", "b"]);
    // The others kept their z.
    assert_eq!(els.iter().find(|e| e.common().name == "b").unwrap().common().z, 1.0);
}

#[test]
fn duplicate_delete_and_nested_parts() {
    let pal = Palette::default();
    let mut els = vec![ops::new_element(Kind::Stack, ViewKind::Games, &pal, "info".into())];
    let p = ElPath::top(0).child(ops::Nest::Children, 0);
    assert!(ops::get(&els, &p).is_some());
    let np = ops::duplicate(&mut els, &p).unwrap();
    assert_eq!(np, ElPath::top(0).child(ops::Nest::Children, 1));
    assert_eq!(ops::get(&els, &np).unwrap().common().name, "info_title_copy");
    let moved = ops::shift_nested(&mut els, &np, 1).unwrap();
    assert_eq!(moved.sub[0].1, 2);
    assert!(ops::delete(&mut els, &moved).is_some());
    let Element::Stack { children, .. } = &els[0] else { panic!() };
    assert_eq!(children.len(), 2);
    let top = ops::duplicate(&mut els, &ElPath::top(0)).unwrap();
    assert_eq!(top, ElPath::top(1));
    assert_eq!(els[1].common().pos, [0.07, 0.32]);

    // A copy made inside an item template needs an id free in the template, which is a scope
    // of its own: `title_copy` is taken there, while the view around it knows nothing of it.
    let src = current_theme(
        r##"
[[games.elements]]
type = "grid"
id = "grid"
name = "Covers"
[[games.elements.item_elements]]
type = "text"
id = "title"
name = "Title"
[[games.elements.item_elements]]
type = "text"
id = "title_copy"
name = "Spare"
"##,
    );
    let mut view = ThemeFile::parse(&src).unwrap().games;
    let p = ElPath::top(0).child(ops::Nest::Items, 0);
    let np = ops::duplicate(&mut view.elements, &p).unwrap();
    let copy = ops::get(&view.elements, &np).unwrap().common();
    assert_eq!((copy.name.as_str(), copy.id.as_str()), ("Title_copy", "title_copy-2"));
    assert!(ident::duplicate_ids(&view.elements).is_empty());

    // The parts inside a copied group share the screen's scope with the originals, so they get
    // new ids too; an item template inside is a scope of its own and keeps its ids.
    let src = current_theme(
        r##"
[[games.elements]]
type = "stack"
id = "info"
name = "Info"
[[games.elements.children]]
type = "text"
id = "title"
name = "Title"
[[games.elements.children]]
type = "stack"
id = "meta"
name = "Meta"
[[games.elements.children.children]]
type = "text"
id = "year"
name = "Year"
[[games.elements.children]]
type = "grid"
id = "shots"
name = "Shots"
[[games.elements.children.item_elements]]
type = "text"
id = "caption"
name = "Caption"
"##,
    );
    let mut view = ThemeFile::parse(&src).unwrap().games;
    // Boxes are for desktop views, so this one is made the way the creator holds it.
    let genres = "type = \"box\"\nid = \"genres\"\nname = \"Genres\"\nrepeat = \"{game.genres}\"\n\
                  [[children]]\ntype = \"text\"\nid = \"title\"\nname = \"Chip\"\n";
    let genres = Element::from_table(toml::from_str(genres).unwrap());
    assert!(genres.repeats());
    let Element::Stack { children, .. } = &mut view.elements[0] else { panic!() };
    children.push(genres);
    let np = ops::duplicate(&mut view.elements, &ElPath::top(0)).unwrap();
    let ids_in = |view: &crate::theme::View, p: &ElPath| {
        let mut ids = vec![];
        ops::get(&view.elements, p).unwrap().for_each_nested(&mut |e| ids.push(e.common().id.clone()));
        ids
    };
    assert_eq!(
        ids_in(&view, &np),
        ["info_copy", "title-2", "meta-2", "year-2", "shots-2", "caption", "genres-2", "title"]
    );
    assert!(ident::duplicate_ids(&view.elements).is_empty());
    // A repeated box is a scope of its own too, whether it is copied or inside the copy: its
    // `title` is not the screen's.
    let genres = ElPath::top(0).child(ops::Nest::Children, 3);
    let np = ops::duplicate(&mut view.elements, &genres).unwrap();
    assert_eq!(ids_in(&view, &np), ["genres_copy", "title"]);
    assert!(ident::duplicate_ids(&view.elements).is_empty());
}

#[test]
fn the_check_page_says_why_patches_by_name_were_left_by_name() {
    let theme = |parts: usize, variants: usize| {
        let mut src = String::new();
        for _ in 0..parts {
            src.push_str("[[games.elements]]\ntype = \"text\"\nname = \"title\"\n");
        }
        for i in 0..variants {
            src.push_str(&format!("[variants.v{i}.games.title]\nopacity = 0.5\n"));
        }
        validate::check(&ThemeFile::parse(&src).unwrap(), None)
    };
    let says = |found: &[validate::Finding]| found.iter().any(|f| f.text.contains("go by a name"));
    assert!(says(&theme(1000, 1000)));
    // Placed: nothing to say.
    assert!(!says(&theme(2, 1)));
    // A long text counts in full.
    let mut src = "[[games.elements]]\ntype = \"text\"\nname = \"title\"\n".repeat(200);
    src.push_str(&format!("[variants.Big.games.title]\ntext = \"{}\"\n", "x".repeat(100_000)));
    assert!(says(&validate::check(&ThemeFile::parse(&src).unwrap(), None)));
}

#[test]
fn changes_for_a_variant_shape_or_console_are_stored_as_small_patches() {
    let src = r##"
[theme]
name = "L"
[games]
[[games.elements]]
type = "text"
name = "title"
text = "{game.name}"
pos = [0.1, 0.1]
style = { font_size = 0.05 }
[[games.elements]]
type = "grid"
pos = [0.0, 0.3]
size = [1.0, 0.7]
"##;
    let mut f = ThemeFile::parse(src).unwrap();
    let base = f.games.clone();
    let layer = Layer::Variant("Big".into());
    let lost = ops::edit_in_layer(&mut f, &layer, ViewKind::Games, &ElPath::top(0), |e| {
        e.common_mut().pos[1] = 0.2;
        if let Element::Text { style, .. } = e {
            style.font_size.set(0.08);
        }
    })
    .unwrap();
    assert!(lost.is_empty());
    // The theme itself didn't change; the variant has only what changed.
    assert_eq!(f.games, base);
    let patch = &f.variants["Big"].games["title"];
    assert_eq!(patch.len(), 2, "{patch:?}");
    assert_eq!(patch["style"]["font_size"].as_float().map(|v| v as f32), Some(0.08));
    // The renderer shows it with the variant.
    let p = crate::theme::render::prepare_view_for(&f, ViewKind::Games.into(), None, Some("Big"), None).unwrap();
    assert_eq!(p.view.elements[0].common().pos, [0.1, 0.2]);
    // Editing again builds on the variant's version.
    ops::edit_in_layer(&mut f, &layer, ViewKind::Games, &ElPath::top(0), |e| e.common_mut().opacity.set(0.5)).unwrap();
    assert_eq!(f.variants["Big"].games["title"].len(), 3);
    // An element without an id is given one for its patch.
    ops::edit_in_layer(&mut f, &Layer::Aspect("4:3".into()), ViewKind::Games, &ElPath::top(1), |e| {
        e.common_mut().size[1] = 0.6
    })
    .unwrap();
    assert_eq!(f.games.elements[1].common().id, "grid");
    assert!(f.aspects["4:3"].games.contains_key("grid"));
    // Taking a value away can't be a patch: it is reported.
    let lost = ops::edit_in_layer(&mut f, &Layer::Console("steam".into()), ViewKind::Games, &ElPath::top(0), |e| {
        if let Element::Text { style, .. } = e {
            style.shadow = None;
        }
        e.common_mut().visible_if = None;
    })
    .unwrap();
    assert!(lost.is_empty(), "nothing to take away here: {lost:?}");
    // Back to the theme's own.
    assert!(ops::reset_in_layer(&mut f, &layer, ViewKind::Games, "title"));
    assert!(!f.variants["Big"].games.contains_key("title"));
    // And it all saves.
    assert_eq!(ThemeFile::parse(&f.to_theme_toml(None).unwrap()).unwrap(), f);
}

#[test]
fn a_picture_is_copied_into_the_theme_folder() {
    let dir = themes_dir();
    let theme = dir.path().join("t");
    std::fs::create_dir_all(&theme).unwrap();
    let outside = dir.path().join("My Sunset!.PNG");
    std::fs::write(&outside, b"\x89PNG fake").unwrap();
    let rel = files::bring_in(&theme, &outside, Asset::Picture).unwrap();
    assert!(rel.starts_with("pictures/my-sunset-") && rel.ends_with(".png"), "{rel}");
    assert_eq!(std::fs::read(theme.join(&rel)).unwrap(), b"\x89PNG fake");
    // The same file again: the same name; a changed file: a new one.
    assert_eq!(files::bring_in(&theme, &outside, Asset::Picture).unwrap(), rel);
    std::fs::write(&outside, b"\x89PNG other").unwrap();
    assert_ne!(files::bring_in(&theme, &outside, Asset::Picture).unwrap(), rel);
    // Already in the theme: used where it is.
    assert_eq!(files::bring_in(&theme, &theme.join(&rel), Asset::Picture).unwrap(), rel);
    // Not a picture: refused in plain words.
    let txt = dir.path().join("notes.txt");
    std::fs::write(&txt, "x").unwrap();
    let e = files::bring_in(&theme, &txt, Asset::Picture).unwrap_err().to_string();
    assert!(e.contains("isn't a picture"), "{e}");
    let font = dir.path().join("Nice.ttf");
    std::fs::write(&font, b"font").unwrap();
    assert!(files::bring_in(&theme, &font, Asset::Font).unwrap().starts_with("fonts/nice-"));
}

#[test]
fn files_the_creator_writes_are_in_the_themes_index_at_once() {
    let dir = themes_dir();
    let theme = dir.path().join("t");
    crate::test_support::write_file(&theme.join("theme.toml"), b"");
    let mut st = crate::app::AppState::for_test(dir.path());
    let ctx = egui::Context::default();
    let mut dlg = super::CreatorDlg::new();
    dlg.doc = Some(Doc::open("t", theme.clone()).unwrap());
    let indexed = |dlg: &super::CreatorDlg| {
        Theme::new("t", ThemeFile::default(), Some(dlg.doc.as_ref().unwrap().folder().clone()))
    };
    for f in ["fonts/a.ttf", "previews/shot.png", "consoles/card/ps2.png"] {
        crate::test_support::write_file(&theme.join(f), b"x");
    }
    dlg.finished(
        &ctx,
        &mut st,
        super::Done::Brought(super::AssetFor::Font("regular".into()), Ok("fonts/a.ttf".into())),
    );
    assert_eq!(indexed(&dlg).resolve("fonts/a.ttf"), Some(theme.join("fonts/a.ttf")));
    dlg.finished(&ctx, &mut st, super::Done::Captured(Ok("previews/shot.png".into())));
    assert!(indexed(&dlg).resolve("previews/shot.png").is_some());
    let ok = vec![("sony_playstation2".to_string(), "consoles/card/ps2.png".to_string())];
    dlg.finished(&ctx, &mut st, super::Done::ConsolePictures("card".into(), ok, vec![]));
    let d = dlg.doc.as_ref().unwrap();
    let t = Theme::new("t", d.file.clone(), Some(d.folder().clone()));
    let own = &t.own_art()["sony_playstation2"];
    assert_eq!(own.get(console_art::ArtKind::Card), Some(theme.join("consoles/card/ps2.png").as_path()));
}

#[test]
fn the_check_page_tells_a_refused_path_from_a_missing_one() {
    let dir = themes_dir();
    let theme = dir.path().join("t");
    crate::test_support::write_file(&theme.join("images/Logo.PNG"), b"x");
    crate::test_support::write_file(&theme.join("images/bg.png"), b"x");
    crate::test_support::write_file(&dir.path().join("elsewhere/out.png"), b"x");
    std::os::unix::fs::symlink(dir.path().join("elsewhere/out.png"), theme.join("images/out.png")).unwrap();
    let image = |p: &str| format!("[[games.elements]]\ntype = \"image\"\npath = \"{p}\"\n");
    let src: String = [
        "../x.png",
        "/etc/x.png",
        "~/x.png",
        "images/logo.png",
        "images/gone.png",
        "images/out.png",
        "images/bg.png",
        "./images/bg.png",
    ]
    .map(image)
    .concat();
    let found = validate::check(&ThemeFile::parse(&src).unwrap(), Some(&crate::theme::paths::ThemeFolder::open(theme)));
    let says = |p: &str| -> Vec<&str> {
        found.iter().filter(|f| f.text.contains(&format!("“{p}”"))).map(|f| f.text.as_str()).collect()
    };
    for p in ["../x.png", "/etc/x.png", "~/x.png"] {
        assert!(matches!(&says(p)[..], [t] if t.contains("leaves the theme's folder")), "{p}: {found:?}");
    }
    assert!(matches!(&says("images/logo.png")[..], [t] if t.contains("it holds “images/Logo.PNG”")), "{found:?}");
    assert!(
        matches!(&says("images/gone.png")[..], [t] if t.ends_with("which isn't in the theme folder.")),
        "{found:?}"
    );
    // A file the author sees in their file manager, which the index refuses: a link leading out.
    assert!(
        matches!(&says("images/out.png")[..], [t] if t.contains("is in the theme folder, but Lodestar doesn't use it")),
        "{found:?}"
    );
    assert!(says("images/bg.png").is_empty() && says("./images/bg.png").is_empty(), "{found:?}");
}

#[test]
fn the_preview_pictures_come_from_the_themes_own_files() {
    let dir = themes_dir();
    let theme = dir.path().join("t");
    crate::test_support::write_file(&theme.join("theme.toml"), b"");
    crate::test_support::write_file(&theme.join("previews/shot.png"), b"x");
    crate::test_support::write_file(&dir.path().join("elsewhere/out.png"), b"x");
    std::os::unix::fs::symlink(dir.path().join("elsewhere/out.png"), theme.join("previews/out.png")).unwrap();
    let doc = Doc::open("t", theme.clone()).unwrap();
    let path = |p: &str| super::pages::preview_path(&doc, p);
    assert_eq!(path("previews/shot.png"), Some(theme.join("previews/shot.png")));
    for p in ["../shot.png", "/etc/x.png", "~/x.png", "previews/out.png", "previews/gone.png"] {
        assert_eq!(path(p), None, "{p}");
    }
}

#[test]
fn console_pictures_are_matched_by_the_usual_file_names() {
    let colls = vec![
        crate::library::Collection {
            kind: crate::library::CollectionKind::Source(crate::model::Source::Steam),
            name: "Steam".into(),
        },
        crate::library::Collection { kind: crate::library::CollectionKind::Favorites, name: "Favourites".into() },
    ];
    let m = |s: &str| super::pages::match_console(s, &colls);
    assert_eq!(m("ps2").as_deref(), Some("sony_playstation2"));
    assert_eq!(m("PS2").as_deref(), Some("sony_playstation2"));
    assert_eq!(m("sony_playstation2").as_deref(), Some("sony_playstation2"));
    assert_eq!(m("snes").as_deref(), Some("nintendo_super_nes"));
    assert!(m("megadrive").is_some());
    assert!(m("n64").is_some());
    assert_eq!(m("Nintendo 64"), m("n64"));
    assert_eq!(m("steam").as_deref(), Some("steam"));
    assert_eq!(m("favourites").as_deref(), Some("favorites"));
    assert_eq!(m("auto-allgames").as_deref(), Some("all"));
    assert_eq!(m("not a console"), None);
    // A folder of them: matched ones copied into the theme, the rest listed for review.
    let dir = themes_dir();
    let theme = dir.path().join("t");
    let pics = dir.path().join("pics");
    std::fs::create_dir_all(&theme).unwrap();
    std::fs::create_dir_all(&pics).unwrap();
    for f in ["ps2.png", "snes.jpg", "readme.png", "notes.txt"] {
        std::fs::write(pics.join(f), f.as_bytes()).unwrap();
    }
    let (ok, rest) = super::pages::import_console_folder(&theme, "card", &pics, &colls);
    assert_eq!(ok.len(), 2, "{ok:?}");
    assert_eq!(rest, vec![pics.join("readme.png")]);
    for (_, rel) in &ok {
        assert!(rel.starts_with("consoles/card/") && theme.join(rel).is_file(), "{rel}");
    }
    // Written into [collection_art] and read back by the renderer's model.
    let mut f = ThemeFile::default();
    for (k, rel) in &ok {
        super::pages::set_art(&mut f, k, "card", Some(rel.clone()));
    }
    assert!(f.collection_art["sony_playstation2"].card.as_deref().unwrap().ends_with(".png"));
    let back = ThemeFile::parse(&f.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back.collection_art, f.collection_art);
    super::pages::set_art(&mut f, "sony_playstation2", "card", None);
    assert!(!f.collection_art.contains_key("sony_playstation2"));
    // Not a picture.
    assert!(files::copy_console_picture(&theme, "card", "x", &pics.join("notes.txt")).is_err());
}

#[test]
fn a_new_theme_or_an_added_zip_makes_the_themes_folder() {
    // Nothing makes the themes folder at start (`Paths::ensure`), so whatever writes a theme does.
    let dir = themes_dir();
    std::fs::remove_dir(dir.path()).unwrap();
    let k = files::create(dir.path(), &Template::Builtin("Shelf".into()), "First", "").unwrap();
    let zip = dir.path().with_file_name("first.zip");
    super::zip::export(&dir.path().join(&k), &k, &zip).unwrap();
    std::fs::remove_dir_all(dir.path()).unwrap();
    let imp = super::zip::import(&zip, dir.path()).unwrap();
    assert!(dir.path().join(&imp.key).join("theme.toml").is_file());
}

#[test]
fn writing_a_theme_while_the_themes_folder_is_away_keeps_the_themes_it_had() {
    // A themes folder that isn't there may only be away: moved aside, or on a drive that isn't
    // connected. Whatever writes a theme meanwhile makes a new one, and the themes Lodestar knew
    // keep their identity and import grant, so they are as they were once put back.
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("theme.yaml"), b"Id: Other_1\nName: Other\nMode: Fullscreen\n").unwrap();
    let elsewhere = themes_dir();
    let k = files::create(elsewhere.path(), &Template::Builtin("Shelf".into()), "Zipped", "").unwrap();
    let zip = elsewhere.path().join("zipped.zip");
    super::zip::export(&elsewhere.path().join(&k), &k, &zip).unwrap();
    fn keeps(what: &str, write: impl FnOnce(&mut ThemeManager)) {
        let root = tempfile::tempdir().unwrap();
        let paths = crate::config::Paths {
            home: root.path().join("home"),
            config_dir: root.path().join("config"),
            data_dir: root.path().join("data"),
            cache_dir: root.path().join("cache"),
        };
        let themes = paths.themes_dir();
        let aniki = themes.join("aniki");
        std::fs::create_dir_all(&aniki).unwrap();
        std::fs::write(aniki.join("theme.toml"), "[theme]\nname = \"Aniki\"\norigin = \"playnite\"\n").unwrap();
        std::fs::write(aniki.join("playnite-import.toml"), "playnite_id = \"Aniki_1\"\n").unwrap();
        std::fs::write(paths.db_file(), b"").unwrap();
        paths.ensure();
        crate::theme::identities::start(&paths);
        let mut m = ThemeManager::new(themes.clone());
        let held = |m: &ThemeManager| {
            m.list().iter().any(|i| i.key == "aniki" && i.imported && i.identity == "playnite.aniki-1")
        };
        assert!(held(&m));
        let away = root.path().join("themes-away");
        std::fs::rename(&themes, &away).unwrap();
        write(&mut m);
        assert!(crate::theme::identities::take_away_notice(&themes), "{what}: the player is told");
        m.refresh();
        std::fs::rename(away.join("aniki"), &aniki).unwrap();
        m.refresh();
        assert!(held(&m), "after {what}: {:?}", m.list().iter().find(|i| i.key == "aniki"));
    }
    keeps("Open the themes folder", |m| m.create_folder().unwrap());
    keeps("a new theme", |m| {
        files::create(m.themes_dir(), &Template::Builtin("Shelf".into()), "Mine", "").unwrap();
    });
    keeps("an added .zip", |m| {
        super::zip::import(&zip, m.themes_dir()).unwrap();
    });
    keeps("an import", |m| {
        crate::theme::playnite::import(source.path(), m.themes_dir()).unwrap();
    });
}

#[test]
fn an_upgrade_while_the_themes_folder_is_away_keeps_the_older_imports() {
    // An older Lodestar's imports get their grants on the first run, which waits for the themes
    // folder. When it is away at the first start and a theme is written meanwhile, the folder
    // made for it holds none of them: the first run goes on until they are back, in this run or
    // at the next start.
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("theme.yaml"), b"Id: Other_1\nName: Other\nMode: Fullscreen\n").unwrap();
    let elsewhere = themes_dir();
    let k = files::create(elsewhere.path(), &Template::Builtin("Shelf".into()), "Zipped", "").unwrap();
    let zip = elsewhere.path().join("zipped.zip");
    super::zip::export(&elsewhere.path().join(&k), &k, &zip).unwrap();
    fn keeps(what: &str, back_in_this_run: bool, write: impl FnOnce(&mut ThemeManager)) {
        let root = tempfile::tempdir().unwrap();
        let paths = crate::config::Paths {
            home: root.path().join("home"),
            config_dir: root.path().join("config"),
            data_dir: root.path().join("data"),
            cache_dir: root.path().join("cache"),
        };
        let themes = paths.themes_dir();
        let aniki = themes.join("aniki");
        std::fs::create_dir_all(&aniki).unwrap();
        std::fs::write(aniki.join("theme.toml"), "[theme]\nname = \"Aniki\"\norigin = \"playnite\"\n").unwrap();
        std::fs::write(aniki.join("playnite-import.toml"), "playnite_id = \"Aniki_1\"\n").unwrap();
        std::fs::write(paths.db_file(), b"").unwrap();
        let away = root.path().join("themes-away");
        std::fs::rename(&themes, &away).unwrap();
        paths.ensure();
        crate::theme::identities::start(&paths);
        let mut m = ThemeManager::new(themes.clone());
        write(&mut m);
        assert!(crate::theme::identities::take_away_notice(&themes), "{what}: the player is told");
        m.refresh();
        std::fs::rename(away.join("aniki"), &aniki).unwrap();
        let held = |m: &ThemeManager| {
            m.list().iter().any(|i| i.key == "aniki" && i.imported && i.identity == "playnite.aniki-1")
        };
        if back_in_this_run {
            m.refresh();
            assert!(held(&m), "after {what}: {:?}", m.list().iter().find(|i| i.key == "aniki"));
        }
        // The next start, asked from the command line before anything lists the themes.
        crate::theme::identities::restart(&themes);
        let at = format!("after {what}, back in this run: {back_in_this_run}");
        assert!(crate::theme::identities::import_grant(&themes, "aniki").is_some(), "{at}");
        assert!(held(&ThemeManager::new(themes.clone())), "{at}");
        let record = std::fs::read_to_string(themes.with_file_name("theme-identities.toml")).unwrap();
        assert!(!record.contains("first_run_pending"), "{at}: {record}");
    }
    for back in [false, true] {
        keeps("Open the themes folder", back, |m| m.create_folder().unwrap());
        keeps("a new theme", back, |m| {
            files::create(m.themes_dir(), &Template::Builtin("Shelf".into()), "Mine", "").unwrap();
        });
        keeps("an added .zip", back, |m| {
            super::zip::import(&zip, m.themes_dir()).unwrap();
        });
        keeps("an import", back, |m| {
            crate::theme::playnite::import(source.path(), m.themes_dir()).unwrap();
        });
    }
}

#[test]
fn a_zip_added_to_a_themes_folder_lodestar_made_is_never_taken_for_an_import() {
    // A shared .zip is never an import, whatever records it carries: they are left out when it
    // is added. On a new install, and on an older one whose themes folder is away (it has a
    // library but no record yet, so its first run is still to come).
    for older in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let paths = crate::config::Paths {
            home: home.path().join("home"),
            config_dir: home.path().join("config"),
            data_dir: home.path().join("data"),
            cache_dir: home.path().join("cache"),
        };
        let themes = paths.themes_dir();
        paths.ensure();
        if older {
            std::fs::write(paths.db_file(), b"").unwrap();
        }
        crate::theme::identities::start(&paths);
        let mut list = ThemeManager::new(themes.clone());
        // A shared theme carrying every record an import has, one naming a folder elsewhere.
        let elsewhere = home.path().join("private");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("theme.yaml"), b"Id: Private_1\nName: Private\n").unwrap();
        let record = format!("source = {:?}\nmode = \"fullscreen\"\nplaynite_id = \"Row_1\"\n", elsewhere.display());
        let zip = home.path().join("row.zip");
        write_zip(
            &zip,
            &[
                ("row/theme.toml", b"[theme]\nname = \"Row\"\norigin = \"playnite\"\n", true),
                ("row/playnite-import.toml", record.as_bytes(), true),
                ("row/playnite-options.toml", b"[[options]]\nkey = \"x\"\neffect = true\n", true),
                ("row/install.toml", b"index = \"playnite\"\nid = \"Row_1\"\n", true),
                ("row/playnite-source/theme.yaml", b"Id: Row_1\nName: Row\n", true),
            ],
        );
        let imp = super::zip::import(&zip, &themes).unwrap();
        // Only an older install may have themes away.
        assert_eq!(crate::theme::identities::take_away_notice(&themes), older);
        for name in ["install.toml", "playnite-import.toml", "playnite-options.toml", "playnite-source"] {
            assert!(!themes.join(&imp.key).join(name).exists(), "{name}");
        }
        list.refresh();
        let info = list.list().iter().find(|i| i.key == imp.key).unwrap();
        assert!(!info.imported && info.identity == format!("dir.{}", imp.key), "older {older}: {info:?}");
        assert!(crate::theme::playnite::apply_options(&themes, &imp.key, &Default::default()).is_err());
        // Nor at the next start, which ends an older install's first run.
        crate::theme::identities::restart(&themes);
        let list = ThemeManager::new(themes.clone());
        let info = list.list().iter().find(|i| i.key == imp.key).unwrap();
        assert!(!info.imported, "older {older}, next start: {info:?}");
    }
}

#[test]
fn a_zip_added_while_the_themes_folder_is_away_never_takes_an_imports_grant() {
    // The folder made meanwhile keeps the record's grants, for when the themes come back. A zip
    // unpacked under an import's folder name, carrying a record of that import, stays a theme
    // of its own.
    let root = tempfile::tempdir().unwrap();
    let paths = crate::config::Paths {
        home: root.path().join("home"),
        config_dir: root.path().join("config"),
        data_dir: root.path().join("data"),
        cache_dir: root.path().join("cache"),
    };
    let themes = paths.themes_dir();
    let aniki = themes.join("aniki");
    std::fs::create_dir_all(&aniki).unwrap();
    std::fs::write(aniki.join("theme.toml"), "[theme]\nname = \"aniki\"\norigin = \"playnite\"\n").unwrap();
    std::fs::write(aniki.join("playnite-import.toml"), "playnite_id = \"Aniki_1\"\n").unwrap();
    std::fs::write(paths.db_file(), b"").unwrap();
    paths.ensure();
    crate::theme::identities::start(&paths);
    let mut m = ThemeManager::new(themes.clone());
    assert!(m.list().iter().any(|i| i.key == "aniki" && i.imported));
    std::fs::rename(&themes, root.path().join("themes-away")).unwrap();
    let elsewhere = root.path().join("private");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let record = format!("source = {:?}\nmode = \"fullscreen\"\nplaynite_id = \"Aniki_1\"\n", elsewhere.display());
    let zip = root.path().join("aniki.zip");
    write_zip(
        &zip,
        &[
            ("aniki/theme.toml", b"[theme]\nname = \"aniki\"\norigin = \"playnite\"\n", true),
            ("aniki/playnite-import.toml", record.as_bytes(), true),
            ("aniki/playnite-options.toml", b"[[options]]\nkey = \"x\"\neffect = true\n", true),
            ("aniki/install.toml", b"index = \"playnite\"\nid = \"Aniki_1\"\n", true),
            ("aniki/playnite-source/theme.yaml", b"Id: Aniki_1\nName: aniki\n", true),
        ],
    );
    assert_eq!(super::zip::import(&zip, &themes).unwrap().key, "aniki");
    for name in ["install.toml", "playnite-import.toml", "playnite-options.toml", "playnite-source"] {
        assert!(!themes.join("aniki").join(name).exists(), "{name}");
    }
    m.refresh();
    let info = m.list().iter().find(|i| i.key == "aniki").unwrap();
    assert!(!info.imported, "{info:?}");
    assert!(crate::theme::playnite::apply_options(&themes, "aniki", &Default::default()).is_err());
}

#[test]
fn a_theme_exported_as_zip_imports_as_a_new_theme() {
    let dir = themes_dir();
    let k = files::create(dir.path(), &Template::Builtin("Shelf".into()), "Zip me", "").unwrap();
    let tdir = dir.path().join(&k);
    std::fs::create_dir_all(tdir.join("pictures")).unwrap();
    std::fs::write(tdir.join("pictures/a.png"), vec![7u8; 5000]).unwrap();
    std::fs::write(tdir.join(".hidden"), b"x").unwrap();
    let zip = dir.path().join("out.zip");
    assert_eq!(super::zip::export(&tdir, &k, &zip).unwrap(), 2);
    let entries = crate::emulation::zipread::list_uncached(&zip).unwrap();
    let mut names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    names.sort();
    assert_eq!(names, [format!("{k}/pictures/a.png"), format!("{k}/theme.toml")]);
    let other = themes_dir();
    let imp = super::zip::import(&zip, other.path()).unwrap();
    assert_eq!(imp.name, "Zip me");
    let back = other.path().join(&imp.key);
    assert_eq!(std::fs::read(back.join("pictures/a.png")).unwrap(), vec![7u8; 5000]);
    assert_eq!(
        ThemeFile::parse(&std::fs::read_to_string(back.join("theme.toml")).unwrap()).unwrap(),
        Doc::open(&k, tdir).unwrap().file
    );
    // Importing again never replaces it: a second folder.
    let again = super::zip::import(&zip, other.path()).unwrap();
    assert_ne!(again.key, imp.key);
    // No work folders are left behind.
    let left: Vec<String> = std::fs::read_dir(other.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(left.iter().all(|n| !n.starts_with('.')), "{left:?}");
}

#[test]
fn an_exported_theme_leaves_lodestars_own_records_out() {
    let dir = themes_dir();
    let k = files::create(dir.path(), &Template::Builtin("Shelf".into()), "Shared", "").unwrap();
    let tdir = dir.path().join(&k);
    for rel in [
        "install.toml",
        "playnite-import.toml",
        "playnite-options.toml",
        "playnite-source/theme.yaml",
        "pictures/install.toml",
    ] {
        crate::test_support::write_file(&tdir.join(rel), b"x = 1\n");
    }
    let zip = dir.path().join("out.zip");
    assert_eq!(super::zip::export(&tdir, &k, &zip).unwrap(), 2);
    let mut names: Vec<String> =
        crate::emulation::zipread::list_uncached(&zip).unwrap().into_iter().map(|e| e.name).collect();
    names.sort();
    // A file of that name deeper down is the theme's own.
    assert_eq!(names, [format!("{k}/pictures/install.toml"), format!("{k}/theme.toml")]);
    let toml = std::fs::metadata(tdir.join("theme.toml")).unwrap().len();
    assert_eq!(super::zip::export_size(&tdir), (2, toml + 6));
}

#[test]
fn hostile_or_wrong_zips_are_refused_and_leave_nothing() {
    let dir = themes_dir();
    let themes = dir.path().join("themes");
    let try_zip = |name: &str, entries: &[(&str, &[u8], bool)]| {
        let z = dir.path().join(name);
        write_zip(&z, entries);
        super::zip::import(&z, &themes)
    };
    let good = b"[theme]\nname = \"Evil\"\n" as &[u8];
    // A path leading out of the folder is never written (the zip reader leaves such entries out).
    let t = try_zip(
        "trav.zip",
        &[("theme.toml", good, false), ("../escaped.txt", b"x", false), ("a/../../up.txt", b"x", false)],
    );
    assert!(!dir.path().join("escaped.txt").exists() && !dir.path().join("up.txt").exists());
    if let Ok(t) = t {
        assert!(!themes.join(&t.key).join("escaped.txt").exists());
        std::fs::remove_dir_all(themes.join(&t.key)).unwrap();
    }
    let abs = dir.path().join("abs-evil.txt");
    let t = try_zip("abs.zip", &[("theme.toml", good, false), (abs.to_str().unwrap(), b"x", false)]);
    assert!(!abs.exists(), "an absolute path is never written");
    if let Ok(t) = t {
        std::fs::remove_dir_all(themes.join(&t.key)).unwrap();
    }
    for bad in ["/etc/x", "../x", "a/../../x", "C:/x", "C:\\x", ""] {
        assert_eq!(super::zip::safe_rel(bad), None, "{bad}");
    }
    assert_eq!(super::zip::safe_rel("./a/b.png"), Some(std::path::PathBuf::from("a/b.png")));
    let e = try_zip("none.zip", &[("readme.txt", b"hi", false)]).unwrap_err().to_string();
    assert!(e.contains("isn't a Lodestar theme"), "{e}");
    let e = try_zip("other.zip", &[("mytheme/theme.xml", b"<theme/>", false)]).unwrap_err().to_string();
    assert!(e.contains("another program"), "{e}");
    let e = try_zip("bad.zip", &[("theme.toml", b"this is = = not toml", false)]).unwrap_err().to_string();
    assert!(e.contains("mistake"), "{e}");
    let e = try_zip("deep.zip", &[("a/theme.toml", good, false), ("b/x.png", b"x", false)]).unwrap_err().to_string();
    assert!(e.contains("isn't at the top"), "{e}");
    let not_zip = dir.path().join("plain.zip");
    std::fs::write(&not_zip, b"not a zip at all").unwrap();
    assert!(super::zip::import(&not_zip, &themes).is_err());
    // Nothing was added, no work folder left.
    let left: Vec<_> = std::fs::read_dir(&themes).map(|r| r.flatten().collect()).unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
    // A good one, with an executable inside: added, but nothing is executable.
    let ok =
        try_zip("ok.zip", &[("Evil/theme.toml", good, true), ("Evil/run.sh", b"#!/bin/sh\nrm -rf ~", false)]).unwrap();
    use std::os::unix::fs::PermissionsExt;
    let m = std::fs::metadata(themes.join(&ok.key).join("run.sh")).unwrap().permissions().mode();
    assert_eq!(m & 0o111, 0);
}

#[test]
fn the_check_explains_problems_in_plain_words() {
    let src = current_theme(
        r##"name = ""
[games]
[[games.elements]]
type = "text"
id = "t"
text = "{gmae.name}"
style = { font = "fancy" }
[[games.elements]]
type = "image"
id = "t"
path = "pictures/missing.png"
pos = [1.5, 0.0]
size = [0.2, 0.2]
sparkle = 3
[variants.V.games.nope]
opacity = 0.5
[aspects.wide.games.t]
opacity = 0.5
"##,
    );
    let f = ThemeFile::parse(&src).unwrap();
    let dir = themes_dir();
    let found = validate::check(&f, Some(&crate::theme::paths::ThemeFolder::open(dir.path().to_path_buf())));
    let texts: Vec<&str> = found.iter().map(|x| x.text.as_str()).collect();
    let has = |s: &str| texts.iter().any(|t| t.contains(s));
    assert!(has("needs a name"), "{texts:#?}");
    assert!(has("no list to pick games"));
    assert!(has("no list to pick collections"));
    assert!(has("{gmae.name}"));
    assert!(has("font “fancy”"));
    assert!(has("missing.png"));
    assert!(has("outside the screen"));
    assert!(has("have the id “t”"));
    assert!(has("sparkle"));
    assert!(has("no element there has that id"));
    assert!(has("“wide” isn't a shape"));
    // Problems come first.
    assert_eq!(found[0].level, Level::Problem);
}

#[test]
fn an_element_edited_as_toml_reads_back() {
    let pal = Palette::default();
    for k in [Kind::Stack, Kind::Carousel, Kind::Title, Kind::Backdrop] {
        let e = ops::new_element(k, ViewKind::Games, &pal, "x".into());
        let t = super::inspector::element_toml(&e);
        assert!(t.starts_with("type = "), "{t}");
        assert_eq!(super::inspector::parse_element(&t).unwrap(), e, "{t}");
    }
    assert!(super::inspector::parse_element("type = \"nonsense\"").is_err());
    // Typed text is held to the theme file's limits, and never upgraded.
    let deep = format!("type = \"text\"\nnote = {}1{}", "[".repeat(70), "]".repeat(70));
    assert!(super::inspector::parse_element(&deep).unwrap_err().contains("deep"));
    let named = super::inspector::parse_element("type = \"text\"\nname = \"Title\"").unwrap();
    assert_eq!(named.common().id, "");
}

#[test]
fn sharing_details_are_checked_and_suggested() {
    let id = super::pages::suggest_id("Robin K.", "Night Shelf!");
    assert!(id.starts_with("robin-k.night-shelf.") && id.len() == "robin-k.night-shelf.".len() + 6, "{id}");
    assert!(super::pages::is_semver("1.10.0"));
    assert!(!super::pages::is_semver("1.0"));
    let mut f = ThemeFile::default();
    // A new theme already has a version in three parts.
    assert_eq!(super::pages::sharing_gaps(&f).len(), 5);
    f.theme.author = "Me".into();
    f.theme.id = "me-theme".into();
    f.theme.version = "1.0.0".into();
    f.theme.license = "CC-BY-4.0".into();
    f.theme.summary = "Nice".into();
    f.theme.previews = vec!["previews/games.png".into()];
    assert!(super::pages::sharing_gaps(&f).is_empty());
    f.theme.repository = "file:///etc".into();
    f.theme.port_of = "Someone's design".into();
    assert_eq!(super::pages::sharing_gaps(&f).len(), 2);
    f.theme.repository = "https://example.org/me/theme".into();
    f.theme.permission = "https://example.org/allowed".into();
    assert!(super::pages::sharing_gaps(&f).is_empty());
    // The details are part of the format and survive a save.
    let back = ThemeFile::parse(&f.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back.theme, f.theme);
    // One spelling only: `licence` is a key Lodestar doesn't know.
    let t = ThemeFile::parse("[theme]\nlicence = \"MIT\"\n").unwrap();
    assert_eq!(t.theme.license, "");
}

#[test]
fn a_light_scheme_recolours_what_a_theme_takes_from_its_palette() {
    let (_, src) = builtin::SOURCES[0];
    let mut f = ThemeFile::parse(src).unwrap();
    f.color_schemes.insert("light".into(), super::pages::light_scheme(&f.palette));
    // A key that names a palette entry follows the scheme; a colour written out stays.
    let rect = ThemeFile::parse("[[games.elements]]\ntype = \"rect\"\ncolor = \"@surface\"\n").unwrap();
    f.games.elements.push(rect.games.elements[0].clone());
    // The element came from a file of its own, so this theme is filled again (as the creator's
    // every change is) before its colours mean anything here.
    crate::theme::fill::load(&mut f);
    let l = f.with_color_scheme("light");
    assert!(!l.palette.dark);
    assert_ne!(l.palette.surface, f.palette.surface);
    let paint = |f: &ThemeFile| match f.games.elements.last().expect("the rect") {
        Element::Rect { color, .. } => color.average(),
        e => panic!("{e:?}"),
    };
    assert_eq!(paint(&l), l.palette.surface);
    assert_eq!(paint(&f), f.palette.surface);
    assert_eq!(ThemeFile::parse(&f.to_theme_toml(None).unwrap()).unwrap(), f);
}

#[test]
fn new_theme_names_never_pile_up_my() {
    use super::start::new_theme_name;
    assert_eq!(new_theme_name("Northline", &[]), "My Northline");
    assert_eq!(new_theme_name("Northline", &["My Northline"]), "My Northline 2");
    assert_eq!(new_theme_name("My Northline", &["My Northline"]), "My Northline 2");
    assert_eq!(new_theme_name("My Northline 2", &["My Northline", "My Northline 2"]), "My Northline 3");
    assert_eq!(new_theme_name("My Northline", &[]), "My Northline", "a free name is kept as it is");
}

#[test]
fn a_value_that_cant_be_read_follows_its_element_through_moves_copies_and_undo() {
    let src = "[[games.elements]]\ntype = \"stack\"\nname = \"row1\"\ngap = \"wide\"\n\
               [[games.elements]]\ntype = \"stack\"\nname = \"row2\"\n";
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    let gap_of = |d: &Doc, name: &str| -> Option<String> {
        let t: toml::Table = toml::from_str(&d.text().unwrap()).unwrap();
        let els = t["games"]["elements"].as_array().unwrap().clone();
        let e = els.into_iter().find(|e| e["name"].as_str() == Some(name))?;
        e.get("gap").map(|g| g.to_string())
    };
    assert!(d.change("Move", |f| f.games.elements.swap(0, 1)));
    assert_eq!(gap_of(&d, "row1").as_deref(), Some("\"wide\""));
    assert_eq!(gap_of(&d, "row2"), None, "the element now at its old place doesn't get it");
    assert!(d.change("Copy", |f| {
        let mut c = f.games.elements[1].clone();
        c.common_mut().name = "row3".into();
        f.games.elements.push(c);
    }));
    assert_eq!(gap_of(&d, "row3").as_deref(), Some("\"wide\""));
    assert!(d.undo() && d.undo());
    assert_eq!(gap_of(&d, "row1").as_deref(), Some("\"wide\""));
    // Editing the key writes the new value; the Check page named it before.
    assert!(validate::check(&d.file, None).iter().any(|f| f.text.contains("“gap” can't be read")));
    assert!(d.change("Gap", |f| if let Element::Stack { gap, .. } = &mut f.games.elements[0] {
        gap.set(0.01);
    }));
    assert_eq!(gap_of(&d, "row1").as_deref(), Some("0.01"));
}

#[test]
fn an_edit_of_a_section_the_theme_couldnt_read_reaches_the_file() {
    let mut d = Doc::new("t".into(), "/nonexistent".into(), "palette = 5\n").unwrap();
    assert!(d.change("Accent", |f| f.palette.accent = Color::parse("#ff0000").unwrap()));
    let t: toml::Table = toml::from_str(&d.text().unwrap()).unwrap();
    assert_eq!(t["palette"]["accent"].as_str(), Some("#ff0000"), "{t:?}");
}

#[test]
fn duplicating_a_part_the_theme_cant_read_gives_the_copy_its_own_id_and_name() {
    let src =
        "[[games.elements]]\ntype = \"sparkles\"\nid = \"fx\"\nname = \"Sparkles\"\ndensity = 3\nmood = \"calm\"\n";
    let mut d = Doc::new("t".into(), "/nonexistent".into(), src).unwrap();
    assert!(d.change("Duplicate", |f| {
        ops::duplicate(&mut f.games.elements, &ElPath::top(0)).unwrap();
    }));
    assert!(ident::duplicate_ids(&d.file.games.elements).is_empty(), "the copy has an id of its own");
    let back = ThemeFile::parse(&d.text().unwrap()).unwrap();
    let els = &back.games.elements;
    assert_eq!(els.len(), 2);
    let parts: Vec<(&str, &str, i64)> = els
        .iter()
        .map(|e| match e {
            Element::Unknown { common, raw, .. } => {
                assert_eq!(raw["mood"].as_str(), Some("calm"), "the part keeps its own keys");
                (common.id.as_str(), common.name.as_str(), raw["density"].as_integer().unwrap())
            }
            e => panic!("{e:?}"),
        })
        .collect();
    assert_ne!(parts[0].0, parts[1].0, "{parts:?}");
    assert_ne!(parts[0].1, parts[1].1, "{parts:?}");
    assert_eq!(parts[0].2, 3);
    assert_eq!(parts[1].2, 3);
}
#[test]
fn the_check_walks_past_an_unknown_element_without_entering_it() {
    let src = r##"
[[games.elements]]
type = "stack"
id = "tabs"
[[games.elements.children]]
type = "hologram"
id = "future"
visible_if = "{collection.key} == steam"
[[games.elements.children.children]]
type = "text"
visible_if = "{collection.key} == gog"
[[games.elements.children]]
type = "text"
id = "all"
visible_if = "{collection.key} == all"
"##;
    let f = ThemeFile::parse(src).unwrap();
    let found = validate::check(&f, None);
    let unknown: Vec<_> = found.iter().filter(|x| x.text.contains("can't be read")).collect();
    assert_eq!(unknown.len(), 1, "{found:#?}");
    assert_eq!(unknown[0].at.as_ref().map(|(_, p)| p.clone()), Some(ElPath::top(0).child(ops::Nest::Children, 0)));
}

#[test]
fn a_reference_follows_the_palette_until_the_author_types_a_value_in() {
    let src = "[palette]\naccent = \"#4c8dff\"\ngap = 12\n\
               [[games.elements]]\ntype = \"stack\"\nid = \"row\"\nbackground = \"@accent\"\ngap = \"@gap\"\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"bar\"\ncolor = \"@accent\"\n";
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    let back = |d: &Doc| -> toml::Table { toml::from_str(&d.text().unwrap()).unwrap() };
    let paint = |d: &Doc, i: usize| match &d.file.games.elements[i] {
        Element::Stack { background: Some(b), .. } | Element::Rect { color: b, .. } => b.average(),
        e => panic!("{e:?}"),
    };
    assert_eq!(paint(&d, 0), Color::parse("#4c8dff").unwrap());

    // A palette edit reaches every key that names the entry, in the model and in the file.
    assert!(d.change("Accent", |f| f.palette.accent = Color::parse("#ff8a3d").unwrap()));
    assert_eq!((paint(&d, 0), paint(&d, 1)), (Color::parse("#ff8a3d").unwrap(), Color::parse("#ff8a3d").unwrap()));
    assert_eq!(back(&d)["games"]["elements"][0]["background"].as_str(), Some("@accent"), "still follows it");

    // Picking a swatch links a key; the fill after the change gives it the entry's value.
    assert!(d.change("Pick", |f| {
        let palette = f.palette.clone();
        if let Element::Rect { border_color, .. } = &mut f.games.elements[1] {
            let mut c = crate::theme::Ref::new(Color::WHITE);
            assert!(super::widgets::apply_colour(&mut c, Color::WHITE, Some("accent"), &palette));
            *border_color = Some(c);
        }
    }));
    let Element::Rect { border_color, .. } = &d.file.games.elements[1] else { panic!() };
    assert_eq!(border_color.as_ref().map(crate::theme::Ref::get), Color::parse("#ff8a3d"));

    // Typing a colour into a key that followed the palette unlinks it: the value is the typed
    // one, the name is gone, and the file holds the colour. Typed through the colour field's
    // own ending, which keeps the name for the fill to find the edit.
    assert!(d.change("Colour", |f| {
        let palette = f.palette.clone();
        let Element::Rect { color: crate::theme::Brush::Solid(c), .. } = &mut f.games.elements[1] else { panic!() };
        assert!(super::widgets::apply_colour(c, Color::parse("#112233").unwrap(), None, &palette));
    }));
    assert_eq!(back(&d)["games"]["elements"][1]["color"].as_str(), Some("#112233"));
    assert!(d.file.references().iter().all(|(key, _)| key != "[games] bar.color"), "{:?}", d.file.references());

    // A number is the same: typing one in unlinks it, and the one that wasn't touched stays.
    assert!(d.change("Gap", |f| {
        if let Element::Stack { gap, .. } = &mut f.games.elements[0] {
            gap.set(0.05);
        }
    }));
    assert_eq!(back(&d)["games"]["elements"][0]["gap"].as_float(), Some(0.05));
    assert_eq!(
        d.file.references(),
        [
            ("[games] row.background".to_string(), "accent".to_string()),
            ("[games] bar.border_color".into(), "accent".into())
        ]
    );

    // A reference goes through a move, a copy and an undo with its element.
    assert!(d.change("Move", |f| f.games.elements.swap(0, 1)));
    assert!(d.change("Copy", |f| {
        let mut c = f.games.elements[1].clone();
        c.common_mut().id = "row2".into();
        f.games.elements.push(c);
    }));
    assert_eq!(back(&d)["games"]["elements"][2]["background"].as_str(), Some("@accent"));
    assert!(d.undo() && d.undo());
    assert_eq!(back(&d)["games"]["elements"][0]["background"].as_str(), Some("@accent"));
}

#[test]
fn picking_a_palette_colour_makes_a_colour_follow_it() {
    // A colour as a 0.18 creator theme wrote it: the accent's value, typed out.
    let src = "[palette]\naccent = \"#4c8dff\"\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"bar\"\ncolor = \"#4c8dff\"\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"glass\"\ncolor = \"#ffffff80\"\n";
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    let pick = |d: &mut Doc, i: usize| {
        assert!(d.change("Pick", |f| {
            let palette = f.palette.clone();
            let Element::Rect { color: Brush::Solid(c), .. } = &mut f.games.elements[i] else { panic!() };
            // What the colour field does when Accent is picked from its menu.
            assert!(super::widgets::apply_colour(c, c.get(), Some("accent"), &palette));
        }));
    };
    pick(&mut d, 0);
    pick(&mut d, 1);
    let text = d.text().unwrap();
    assert!(text.contains("color = \"@accent\""), "{text}");
    // A colour that wasn't opaque keeps its own transparency.
    assert!(text.contains("color = \"@accent/80\""), "{text}");
    assert!(d.change("Accent", |f| f.palette.accent = Color::parse("#ff8a3d").unwrap()));
    let paint = |d: &Doc, i: usize| match &d.file.games.elements[i] {
        Element::Rect { color, .. } => color.average(),
        e => panic!("{e:?}"),
    };
    assert_eq!(paint(&d, 0), Color::parse("#ff8a3d").unwrap());
    assert_eq!(paint(&d, 1), Color::parse("#ff8a3d80").unwrap());
}

#[test]
fn picking_a_palette_colour_over_a_name_the_palette_hasnt_got_draws_it() {
    // A typo the Check page names; the author picks Accent from the colour field's menu.
    let src = "[palette]\naccent = \"#4c8dff\"\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"bar\"\ncolor = \"@acent\"\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"glass\"\ncolor = \"@acent/80\"\n";
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    for i in 0..2 {
        assert!(d.change("Pick", |f| {
            let palette = f.palette.clone();
            let Element::Rect { color: Brush::Solid(c), .. } = &mut f.games.elements[i] else { panic!() };
            assert!(super::widgets::apply_colour(c, c.get(), Some("accent"), &palette));
        }));
    }
    let text = d.text().unwrap();
    assert!(text.contains("color = \"@accent\"\n") && text.contains("color = \"@accent/80\""), "{text}");
    let paint = |i: usize| match &d.file.games.elements[i] {
        Element::Rect { color, .. } => color.average(),
        e => panic!("{e:?}"),
    };
    assert_eq!((paint(0), paint(1)), (Color::parse("#4c8dff").unwrap(), Color::parse("#4c8dff80").unwrap()));
}

#[test]
fn an_optional_fill_shows_the_palette_colour_it_follows() {
    let src = "[palette]\naccent = \"#4c8dff\"\n\
               [[games.elements]]\ntype = \"text\"\nid = \"title\"\ntext = \"x\"\nbackground = \"@accent/80\"\n\
               [[games.elements]]\ntype = \"text\"\nid = \"sub\"\ntext = \"y\"\n\
               background = { stops = [[\"#000000\", 0.0], [\"#ffffff\", 1.0]] }\n";
    let d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    let fill = |i: usize| match &d.file.games.elements[i] {
        Element::Text { background: Some(b), .. } => b.clone(),
        e => panic!("{e:?}"),
    };
    // The field names the entry, and holds the colour drawn.
    let solid = super::widgets::brush_colour(&fill(0));
    assert_eq!(solid.name(), Some("accent"));
    assert_eq!(solid.get(), Color::parse("#4c8dff80").unwrap());
    // Handed back unchanged, it is the fill the theme has, name and all.
    assert_eq!(Brush::Solid(solid), fill(0));
    // A gradient is shown as its average, which follows nothing.
    let average = super::widgets::brush_colour(&fill(1));
    assert_eq!((average.name(), average.get()), (None, fill(1).average()));
}

#[test]
fn a_two_colour_gradient_keeps_the_palette_colours_it_follows() {
    let src = "[palette]\naccent = \"#4c8dff\"\nbackground = \"#101010\"\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"bar\"\n\
               color = { stops = [[\"@accent\", 0.0], [\"#000000\", 1.0]] }\n";
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    // The gradient's editor: one colour picked from the palette, the other left alone.
    assert!(d.change("Pick", |f| {
        let palette = f.palette.clone();
        let Element::Rect { color: Brush::Gradient(g), .. } = &mut f.games.elements[0] else { panic!() };
        super::widgets::edit_two_stops(g, |[_, b], horizontal| {
            *horizontal = true;
            super::widgets::apply_colour(b, b.get(), Some("background"), &palette)
        });
    }));
    let text = d.text().unwrap();
    assert!(text.contains("[\"@accent\", 0.0]") && text.contains("[\"@background\", 1.0]"), "{text}");
    assert!(d.change("Accent", |f| f.palette.accent = Color::parse("#ff8a3d").unwrap()));
    let Element::Rect { color: Brush::Gradient(g), .. } = &d.file.games.elements[0] else { panic!() };
    assert_eq!(g.two_colours(), Some(([Color::parse("#ff8a3d").unwrap(), Color::parse("#101010").unwrap()], true)));
}

#[test]
fn a_value_typed_into_a_palette_reference_is_kept_in_every_layer() {
    let src = "[palette]\naccent = \"#4c8dff\"\ngap = 0.02\n\
               [[games.elements]]\ntype = \"text\"\nid = \"title\"\ntext = \"x\"\n\
               background = \"@accent\"\npadding = \"@gap\"\nstyle = { color = \"@accent\", font_size = \"@gap\" }\n";
    let accent = Color::parse("#4c8dff").unwrap();
    let red = Color::parse("#ff0000").unwrap();
    for layer in [Layer::Aspect("16:10".into()), Layer::Variant("Big".into()), Layer::Console("steam".into())] {
        let mut f = ThemeFile::parse(src).unwrap();
        let base = f.games.clone();
        // Typed the way the inspector's fields type: the value changes, the name is still there.
        ops::edit_in_layer(&mut f, &layer, ViewKind::Games, &ElPath::top(0), |e| {
            if let Element::Text { style, .. } = e {
                style.color.set(red);
                style.font_size.set(0.05);
            }
        })
        .unwrap();
        assert_eq!(f.games, base, "{layer:?}: the theme's own element is untouched");
        let patch = ops::tables(layer.set(&f).unwrap(), ViewKind::Games)["title"].clone();
        let style = patch["style"].as_table().expect("the edit is the layer's");
        assert_eq!(style["color"].as_str(), Some("#ff0000"), "{layer:?}: {patch:?}");
        assert_eq!(style["font_size"].as_float().map(|v| v as f32), Some(0.05), "{layer:?}: {patch:?}");
        assert_eq!(patch.len(), 1, "{layer:?}: only what was typed: {patch:?}");

        // Under that patch the element still draws its other references' values, and an edit of
        // something else leaves them following the palette.
        ops::edit_in_layer(&mut f, &layer, ViewKind::Games, &ElPath::top(0), |e| {
            let Element::Text { style, background, .. } = &*e else { panic!("{e:?}") };
            assert_eq!(style.color.get(), red);
            assert_eq!(background.as_ref().map(Brush::average), Some(accent), "{layer:?}");
            assert_eq!(e.common().padding.as_ref().map(|p| p.left.get()), Some(0.02), "{layer:?}");
            e.common_mut().opacity.set(0.5);
        })
        .unwrap();
        let patch = &ops::tables(layer.set(&f).unwrap(), ViewKind::Games)["title"];
        assert!(!patch.contains_key("background") && !patch.contains_key("padding"), "{layer:?}: {patch:?}");
        assert_eq!(patch["opacity"].as_float(), Some(0.5));

        // The inspector and the element list show the element as the layer draws it.
        let shown = ops::shown_in_layer(&f, &layer, ViewKind::Games, &f.games.elements[0]);
        let Element::Text { style, background, common, .. } = &shown else { panic!("{shown:?}") };
        assert_eq!((style.color.get(), common.opacity.get()), (red, 0.5), "{layer:?}");
        assert_eq!(background.as_ref().map(Brush::average), Some(accent), "{layer:?}");
        assert_eq!(common.padding.as_ref().map(|p| p.left.get()), Some(0.02), "{layer:?}");
        assert_eq!(ops::shown_in_layer(&f, &Layer::Base, ViewKind::Games, &f.games.elements[0]), f.games.elements[0]);
    }
}

#[test]
fn a_value_typed_into_a_name_the_palette_hasnt_got_is_kept() {
    // A typo: no fill gives either key a value, and the author types one in.
    let src = "[palette]\naccent = \"#4c8dff\"\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"bar\"\ncolor = \"@acent\"\nopacity = \"@fade\"\n";
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    assert!(d.change("Type", |f| {
        let Element::Rect { color: Brush::Solid(c), common, .. } = &mut f.games.elements[0] else { panic!() };
        c.set(Color::parse("#ff0000").unwrap());
        common.opacity.set(0.5);
    }));
    assert!(d.file.references().is_empty(), "{:?}", d.file.references());
    let text = d.text().unwrap();
    assert!(text.contains("color = \"#ff0000\"") && text.contains("opacity = 0.5"), "{text}");
    // The normal writer wrote it: it reads back as the model it was written from.
    assert_eq!(ThemeFile::parse(&text).unwrap(), d.file);
    // An unrelated change leaves an unknown name alone: it holds nothing, and nothing was typed.
    let src = "[[games.elements]]\ntype = \"rect\"\nid = \"bar\"\ncolor = \"@acent\"\n";
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    assert!(d.change("Name", |f| f.theme.name = "B".into()));
    assert!(d.text().unwrap().contains("color = \"@acent\""));
}

#[test]
fn the_check_page_names_the_palette_names_the_theme_holds_now() {
    let src = "[palette]\naccent = \"#4c8dff\"\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"bar\"\ncolor = \"@acent\"\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"bg\"\ncolor = \"#000000\"\n";
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    // What the Check page lists, through the list it shows (kept between changes).
    let mut page = super::preview::Preview::default();
    let mut unknown = |d: &Doc| -> Vec<String> {
        page.findings(d).iter().map(|f| f.text.clone()).filter(|t| t.contains("[palette] hasn't got")).collect()
    };
    assert_eq!(unknown(&d).len(), 1, "{:?}", unknown(&d));
    assert!(unknown(&d)[0].contains("acent"));
    // Fixed in the raw pane: the name follows the entry, and the Check page stops naming it.
    let fix = |d: &mut Doc, i: usize, name: &str| {
        let name = name.to_string();
        assert!(d.change("Raw", move |f| {
            let Element::Rect { color, .. } = &mut f.games.elements[i] else { panic!() };
            *color = Brush::Solid(Ref::named(name, None));
        }));
    };
    fix(&mut d, 0, "accent");
    assert!(unknown(&d).is_empty(), "{:?}", unknown(&d));
    // A name mistyped after opening is named too.
    fix(&mut d, 1, "backgroud");
    assert_eq!(unknown(&d).len(), 1, "{:?}", unknown(&d));
    assert!(unknown(&d)[0].contains("backgroud"));
    // Undo and redo show the theme each step puts back.
    assert!(d.undo());
    assert!(unknown(&d).is_empty(), "{:?}", unknown(&d));
    assert!(d.undo());
    assert!(unknown(&d)[0].contains("acent"), "{:?}", unknown(&d));
    assert!(d.redo() && d.redo());
    assert!(unknown(&d)[0].contains("backgroud"), "{:?}", unknown(&d));
}

#[test]
fn the_check_page_says_what_a_palette_name_it_cant_use_draws() {
    let src = "[palette]\naccent = \"#4c8dff\"\ngap = 0.02\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"bar\"\ncolor = \"@gap\"\nopacity = \"@accent\"\n\
               padding = \"@nope\"\nborder_color = \"@nope\"\n";
    let d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    let found: Vec<String> =
        validate::check_doc(&d).into_iter().map(|f| f.text).filter(|t| t.contains("[palette]")).collect();
    assert_eq!(
        found,
        [
            "[games] bar.opacity names “accent”, a colour in the theme's [palette], where a number is needed: \
             0 is used for it.",
            "[games] bar.padding names “nope”, which the theme's [palette] hasn't got: 0 is used for it.",
            "[games] bar.color names “gap”, a number in the theme's [palette], where a colour is needed: \
             nothing is drawn in that colour.",
            "[games] bar.border_color names “nope”, which the theme's [palette] hasn't got: \
             nothing is drawn in that colour.",
        ]
    );
}

#[test]
fn the_check_page_lists_the_first_notes_and_counts_the_rest() {
    use crate::theme::model::limits::NOTES;
    // Each element has a value it can't read, one opening held to its range and a name the
    // fill can't find: the page lists the first of them, the problems first, and one line
    // counts the rest.
    let el = "{ type = \"rect\", z = \"top\", blur = 1e9, padding = \"@a\" },\n";
    let src = format!("[games]\nelements = [\n{}]\n", el.repeat(5_000));
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), &src).unwrap();
    let more = |d: &Doc| -> Vec<String> {
        validate::check_doc(d).into_iter().map(|f| f.text).filter(|t| t.contains("more notes")).collect()
    };
    let found = validate::check_doc(&d);
    assert!(found.len() <= NOTES + 1 + 5, "{}", found.len());
    assert_eq!(found.iter().filter(|f| f.level == Level::Problem && f.text.contains("“a”")).count(), NOTES);
    assert_eq!(found.iter().filter(|f| f.text.contains("“z” can't be read")).count(), 0);
    assert_eq!(
        more(&d),
        [format!("…and {} more notes, not listed here: fix the ones above and check again.", 15_000 - NOTES)]
    );
    // A change keeps the fill's notes to the same count.
    assert!(d.change("Name", |f| f.theme.name = "B".into()));
    assert_eq!(d.filled.len(), NOTES + 1);
}

#[test]
fn the_line_counting_the_notes_left_out_is_the_last_on_the_check_page() {
    let el = "{ type = \"rect\", z = \"top\" },\n";
    let src = format!("[games]\nelements = [\n{}{{ type = \"rect\", opacity = 0.0 }}]\n", el.repeat(1_200));
    let d = Doc::new("t".into(), "/tmp/nowhere".into(), &src).unwrap();
    let found = validate::check_doc(&d);
    assert!(found.iter().any(|f| f.level == Level::Note && f.text.contains("fully transparent")), "{found:#?}");
    assert!(found.last().is_some_and(|f| f.text.starts_with("…and 200 more notes")), "{:#?}", found.last());
}

#[test]
fn a_problem_past_a_thousand_warnings_is_still_on_the_check_page() {
    use crate::theme::model::limits::NOTES;
    let el = "{ type = \"rect\", z = \"top\" },\n";
    let src = format!(
        "[games]\nelements = [\n{}{{ type = \"rect\", id = \"last\", color = \"@nope\" }}]\n",
        el.repeat(1_200)
    );
    let d = Doc::new("t".into(), "/tmp/nowhere".into(), &src).unwrap();
    let found = validate::check_doc(&d);
    let nope: Vec<&validate::Finding> = found.iter().filter(|f| f.text.contains("“nope”")).collect();
    assert_eq!(nope.len(), 1, "{:#?}", &found[..5]);
    assert_eq!(nope[0].level, Level::Problem);
    // It took a warning's place: the page lists as many lines, and counts one more.
    assert_eq!(found.iter().filter(|f| f.text.contains("“z” can't be read")).count(), NOTES - 1);
    assert!(found.iter().any(|f| f.text.starts_with("…and 201 more notes")), "{:#?}", found.last());
}

#[test]
fn a_problem_past_a_thousand_numbers_held_to_their_range_is_still_on_the_check_page() {
    let el = "{ type = \"rect\", blur = \"@big\" },\n";
    let src = format!(
        "[palette]\nbig = 5.0\n[games]\nelements = [\n{}{{ type = \"rect\", id = \"last\", color = \"@nope\" }}]\n",
        el.repeat(1_200)
    );
    let d = Doc::new("t".into(), "/tmp/nowhere".into(), &src).unwrap();
    let found = validate::check_doc(&d);
    let nope: Vec<&validate::Finding> = found.iter().filter(|f| f.text.contains("“nope”")).collect();
    assert_eq!(nope.len(), 1, "{:#?}", &found[..5]);
    assert_eq!(nope[0].level, Level::Problem);
    assert!(found.iter().any(|f| f.text.starts_with("…and 201 more notes")), "{:#?}", found.last());
}

#[test]
fn an_edit_beside_a_number_the_theme_cant_draw_leaves_the_file_as_it_was() {
    // A key whose number isn't finite keeps its default (limits.rs). It must not look like an
    // edit at the next fill, or the save would take the writer's fallback (write.rs).
    let src = "[palette]\naccent = \"#4c8dff\"\n\
               [[games.elements]]\ntype = \"rect\"\nid = \"bar\"\ncolor = \"@accent\"\nopacity = nan\n";
    let mut d = Doc::new("t".into(), "/tmp/nowhere".into(), src).unwrap();
    assert_eq!(d.file.games.elements[0].common().opacity.get(), 1.0);
    assert!(d.change("Name", |f| f.theme.name = "B".into()));
    let text = d.text().unwrap();
    assert!(text.contains("color = \"@accent\""), "{text}");
    assert!(!text.contains("opacity"), "{text}");
    // The normal writer wrote it: it reads back as the model it was written from.
    assert_eq!(crate::theme::ThemeFile::parse(&text).unwrap(), d.file);
}

#[test]
fn a_saved_change_shows_on_the_desktop_when_the_theme_is_in_use_there() {
    let dir = themes_dir();
    let mut st = crate::app::AppState::for_test(dir.path());
    let theme = st.paths.themes_dir().join("mine");
    crate::test_support::write_file(&theme.join("theme.toml"), b"[theme]\nname = \"Mine\"\n");
    st.themes.refresh();
    st.use_theme(crate::theme::parts::Part::Desktop, "mine");
    assert_eq!(st.desktop_theme.key, "mine");
    let mut dlg = super::CreatorDlg::new();
    dlg.doc = Some(Doc::open("mine", theme.clone()).unwrap());
    crate::test_support::write_file(
        &theme.join("theme.toml"),
        b"[theme]\nname = \"Mine\"\n[desktop]\ncontrol_radius = 9.0\n",
    );
    let style = st.style_generation;
    dlg.reload_in_use(&mut st);
    assert_eq!(st.desktop_theme.file.desktop.control_radius, Some(9.0));
    assert!(st.style_generation > style, "the window's look is made again");
}

/// A save of the theme both modes draw is read on the theme worker: the old look stays until
/// the saved one is read, then both modes draw it, and nothing is read on the UI thread.
#[test]
fn a_saved_change_to_the_theme_in_use_is_read_off_the_ui_thread() {
    use crate::theme::parts::Part;
    let dir = themes_dir();
    let mut st = crate::app::AppState::for_test(dir.path());
    let theme = st.paths.themes_dir().join("mine");
    crate::test_support::write_file(&theme.join("theme.toml"), b"[theme]\nname = \"Mine\"\n");
    st.themes.refresh();
    st.use_theme(Part::Desktop, "mine");
    st.use_theme(Part::Controller, "mine");
    let mut dlg = super::CreatorDlg::new();
    dlg.doc = Some(Doc::open("mine", theme.clone()).unwrap());
    let held = st.hold_theme_loads();
    let read_here = crate::theme::full_loads_here();
    let (desktop, controller) = (st.desktop_theme.clone(), st.controller_theme.clone());
    crate::test_support::write_file(
        &theme.join("theme.toml"),
        b"[theme]\nname = \"Mine\"\n[palette]\naccent = \"#abcdef\"\n",
    );
    dlg.reload_in_use(&mut st);
    assert_eq!(held.started(), "mine");
    assert!(
        std::sync::Arc::ptr_eq(&st.desktop_theme, &desktop)
            && std::sync::Arc::ptr_eq(&st.controller_theme, &controller)
    );
    held.release();
    assert_eq!(held.started(), "mine");
    held.release();
    st.settle_theme_loads();
    assert_eq!(st.desktop_theme.file.palette.accent.to_hex(), "#abcdef");
    assert_eq!(st.controller_theme.file.palette.accent.to_hex(), "#abcdef");
    assert_eq!(crate::theme::full_loads_here(), read_here);
    assert_eq!((st.config.desktop_theme.as_str(), st.config.controller.theme.as_str()), ("mine", "mine"));
}

/// One frame of the creator's start page.
fn start_frame(st: &mut crate::app::AppState, d: &mut super::CreatorDlg) {
    let ctx = st.ctx().clone();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1480.0, 900.0))),
        ..Default::default()
    };
    let pal = crate::ui::desktop::Pal::default();
    let mut out = ctx.run_ui(input, |ui| super::start::show(ui, st, d, &pal, &egui::FontFamily::Proportional));
    out.textures_delta.clear();
}

/// The start page reads the user themes on the theme worker: it opens with their cards at
/// once, and each card's colours and picture fill in as its theme is read. A refresh keeps
/// what the cards show until the themes are read again.
#[test]
fn the_start_page_fills_in_its_themes_as_they_are_read() {
    let dir = themes_dir();
    let mut st = crate::app::AppState::for_test(dir.path());
    let themes = st.paths.themes_dir();
    let write = |key: &str, accent: &str| {
        crate::test_support::write_file(
            &themes.join(key).join("theme.toml"),
            format!("[theme]\nname = \"{key}\"\n[palette]\naccent = \"{accent}\"\n"),
        );
    };
    write("a", "#111111");
    write("b", "#333333");
    let held = st.hold_theme_loads();
    let read_here = crate::theme::full_loads_here();
    let mut d = super::CreatorDlg::new();
    start_frame(&mut st, &mut d);
    let builtins = crate::theme::builtin::all().len();
    let accent = |d: &super::CreatorDlg, key: &str| d.start.user_palette(key).accent.to_hex();
    let default = Palette::default().accent.to_hex();
    // Asked for together: whichever the worker took first is read first.
    let first = held.started();
    let (first_accent, second) = if first == "a" { ("#111111", "b") } else { ("#333333", "a") };
    assert_eq!((accent(&d, "a"), accent(&d, "b")), (default.clone(), default));
    assert_eq!(d.start.pictures(), builtins, "no picture before the theme is read");
    held.release();
    assert_eq!(held.started(), second);
    st.poll_theme_loads();
    start_frame(&mut st, &mut d);
    assert_eq!(accent(&d, &first), first_accent);
    assert_eq!(d.start.pictures(), builtins + 1);
    held.release();
    st.settle_theme_loads();
    start_frame(&mut st, &mut d);
    assert_eq!((accent(&d, "a"), accent(&d, "b")), ("#111111".to_string(), "#333333".to_string()));
    assert_eq!(d.start.pictures(), builtins + 2);

    write("a", "#999999");
    d.start.refresh = true;
    start_frame(&mut st, &mut d);
    held.started();
    start_frame(&mut st, &mut d);
    assert_eq!(accent(&d, "a"), "#111111", "the old colours until it is read again");
    held.release();
    held.started();
    held.release();
    st.settle_theme_loads();
    start_frame(&mut st, &mut d);
    assert_eq!(accent(&d, "a"), "#999999");
    assert_eq!(crate::theme::full_loads_here(), read_here, "nothing was read on the UI thread");
}

/// One frame of the whole creator window.
fn creator_frame(st: &mut crate::app::AppState, d: &mut super::CreatorDlg) -> super::CreatorOutcome {
    let ctx = st.ctx().clone();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1480.0, 900.0))),
        ..Default::default()
    };
    let pal = crate::ui::desktop::Pal::default();
    let mut outcome = None;
    let mut out = ctx.run_ui(input, |ui| {
        outcome = Some(super::show(ui.ctx(), st, d, &pal, &egui::FontFamily::Proportional));
    });
    out.textures_delta.clear();
    outcome.expect("a frame")
}

/// The save made a moment after each change writes what a save on quitting writes: the Lodestar
/// the theme needs is in the file.
#[test]
fn a_change_saved_by_itself_names_the_lodestar_the_theme_needs() {
    let dir = themes_dir();
    let mut st = crate::app::AppState::for_test(dir.path());
    let theme = st.paths.themes_dir().join("mine/theme.toml");
    crate::test_support::write_file(&theme, "[theme]\nname = \"Mine\"\n[[games.elements]]\ntype = \"text\"\n");
    let mut d = super::CreatorDlg::open(&st, "mine");
    let mut set = |condition: &str| {
        d.doc.as_mut().unwrap().change("Condition", |f| {
            f.games.elements[0].common_mut().visible_if = Some(condition.into());
        });
        d.changed_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(5));
        while d.doc.as_ref().unwrap().dirty() {
            creator_frame(&mut st, &mut d);
            assert_eq!(d.save_error, None);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        ThemeFile::parse(&std::fs::read_to_string(&theme).unwrap()).unwrap().theme
    };
    let saved = set("({game.favorite} || {art.logo}) && {game.year}");
    assert_eq!((saved.needs.as_str(), saved.made_with.as_str()), ("0.18.11", env!("CARGO_PKG_VERSION")));
    assert_eq!(set("{game.favorite}").needs, "", "nothing newer is used any more");
}

/// The themes the start page asked to read are dropped when it is left, by opening a theme or
/// closing the creator: none of them is kept after it lands.
#[test]
fn leaving_the_start_page_drops_the_themes_it_still_reads() {
    for open_one in [false, true] {
        let dir = themes_dir();
        let mut st = crate::app::AppState::for_test(dir.path());
        for key in ["a", "b"] {
            crate::test_support::write_file(
                &st.paths.themes_dir().join(key).join("theme.toml"),
                format!("[theme]\nname = \"{key}\"\n"),
            );
        }
        let held = st.hold_theme_loads();
        let mut d = super::CreatorDlg::new();
        creator_frame(&mut st, &mut d);
        held.started();
        assert!(st.looking("a") && st.looking("b"));
        if open_one {
            d.open_key(&st, "a");
            assert!(matches!(creator_frame(&mut st, &mut d), super::CreatorOutcome::Keep));
        } else {
            d.close = true;
            assert!(matches!(creator_frame(&mut st, &mut d), super::CreatorOutcome::Close));
        }
        assert!(!st.looking("a") && !st.looking("b"));
        held.release();
        st.settle_theme_loads();
        assert!(held.none_started(), "the other theme was never read");
        assert!(st.take_look("a").is_none() && st.take_look("b").is_none());
    }
}

/// A read the start page asked for and that was dropped before it landed (controller mode's
/// theme menu reads its own) is asked again, so every card fills in.
#[test]
fn the_start_page_asks_again_for_a_theme_whose_read_was_dropped() {
    let dir = themes_dir();
    let mut st = crate::app::AppState::for_test(dir.path());
    crate::test_support::write_file(
        &st.paths.themes_dir().join("a/theme.toml"),
        "[theme]\nname = \"a\"\n[palette]\naccent = \"#111111\"\n",
    );
    let held = st.hold_theme_loads();
    let mut d = super::CreatorDlg::new();
    start_frame(&mut st, &mut d);
    assert_eq!(held.started(), "a");
    st.cancel_looks();
    held.release();
    st.settle_theme_loads();
    start_frame(&mut st, &mut d);
    assert_eq!(held.started(), "a", "asked again");
    held.release();
    st.settle_theme_loads();
    start_frame(&mut st, &mut d);
    assert_eq!(d.start.user_palette("a").accent.to_hex(), "#111111");
    start_frame(&mut st, &mut d);
    assert!(held.none_started(), "asked once more, not every frame");
}
