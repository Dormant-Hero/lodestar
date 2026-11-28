use crate::theme::model::notes::{NoteKind, Wants};
use crate::theme::{Color, Element, PaletteValue, ThemeFile};

/// A theme whose palette has a slot, an extra colour and an extra number.
const PALETTE: &str = "[palette]\naccent = \"#4c8dff\"\nglass = \"#ffffff14\"\ngap = 12\n";

fn load(src: &str) -> (ThemeFile, Vec<crate::theme::Note>) {
    ThemeFile::load(&format!("{PALETTE}{src}")).expect("loads")
}

fn rect(file: &ThemeFile) -> (&crate::theme::Brush, &Option<crate::theme::Ref<Color>>) {
    let Element::Rect { color, border_color, .. } = &file.games.elements[0] else { panic!("not a rect") };
    (color, border_color)
}

#[test]
fn a_colour_takes_the_value_of_the_palette_entry_it_names() {
    let (file, notes) = load(
        "[[games.elements]]\ntype = \"rect\"\nid = \"r\"\n\
         color = \"@accent\"\nborder_color = \"@accent/80\"\ntrack = \"@glass\"\n",
    );
    let (color, border) = rect(&file);
    assert_eq!(color.average(), Color::parse("#4c8dff").unwrap());
    assert_eq!(border.as_ref().unwrap().get(), Color::parse("#4c8dff80").unwrap());
    assert_eq!(border.as_ref().unwrap().name(), Some("accent"));
    let Element::Rect { track, .. } = &file.games.elements[0] else { panic!() };
    assert_eq!(track.as_ref().unwrap().get(), Color::parse("#ffffff14").unwrap());
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn a_colour_naming_an_entry_the_theme_hasnt_got_draws_nothing_and_is_named() {
    let (file, notes) = load("[[games.elements]]\ntype = \"rect\"\nid = \"r\"\ncolor = \"@nope\"\n");
    assert_eq!(rect(&file).0.average(), Color::TRANSPARENT);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].key, "[games] r.color");
    assert!(matches!(&notes[0].kind, NoteKind::UnknownName { name, .. } if name == "nope"));
    // The name stays in the model, so the file keeps it.
    assert!(file.to_theme_toml(None).unwrap().contains("color = \"@nope\""));
}

#[test]
fn a_name_whose_entry_is_removed_draws_nothing_until_the_entry_is_back() {
    let (mut file, _) = load(
        "[[games.elements]]\ntype = \"rect\"\nid = \"r\"\n\
         color = \"@accent\"\nborder_color = \"@glass\"\npadding = \"@gap\"\n",
    );
    let drawn = |file: &ThemeFile| {
        let Element::Rect { border_color, .. } = &file.games.elements[0] else { panic!("not a rect") };
        (border_color.as_ref().unwrap().get(), file.games.elements[0].common().padding.as_ref().unwrap().left.get())
    };
    assert_eq!(drawn(&file), (Color::parse("#ffffff14").unwrap(), 12.0));
    // The creator's palette page takes the entries out; the next fill finds no value for the
    // names, and the theme draws what a save and a new load of it would.
    let glass = file.palette.extra.remove("glass").unwrap();
    let gap = file.palette.extra.remove("gap").unwrap();
    let notes = crate::theme::fill::load(&mut file);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert_eq!(drawn(&file), (Color::TRANSPARENT, 0.0));
    let reloaded = ThemeFile::load(&file.to_theme_toml(None).unwrap()).unwrap().0;
    assert_eq!(drawn(&reloaded), drawn(&file));
    // The names were kept, and nothing was typed in: putting the entries back brings their
    // values back.
    file.palette.extra.insert("glass".into(), glass);
    file.palette.extra.insert("gap".into(), gap);
    assert!(crate::theme::fill::load(&mut file).is_empty());
    assert_eq!(drawn(&file), (Color::parse("#ffffff14").unwrap(), 12.0));
}

#[test]
fn a_palette_entry_holds_a_colour_or_a_number_of_its_own_and_never_a_reference() {
    let (file, notes) = load("");
    assert_eq!(file.palette.accent, Color::parse("#4c8dff").unwrap());
    assert_eq!(file.palette.extra.get("glass"), Some(&PaletteValue::Color(Color::parse("#ffffff14").unwrap())));
    assert_eq!(file.palette.extra.get("gap"), Some(&PaletteValue::Number(12.0)));
    assert!(notes.is_empty(), "{notes:?}");
    // A slot is a slot, never an extra of the same name.
    let (file, _) = load("");
    assert!(!file.palette.extra.contains_key("accent"));
    // An entry that is a reference, or isn't a colour or a number, can't be read.
    let (file, notes) = ThemeFile::load("[palette]\nglass = \"@accent\"\nmood = true\n").unwrap();
    assert!(file.palette.extra.is_empty());
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(keys, ["[palette] glass", "[palette] mood"]);
    assert!(notes.iter().all(|n| matches!(n.kind, NoteKind::Unread { .. })), "{notes:?}");
    // A name no reference could write is kept and named.
    let (file, notes) = ThemeFile::load("[palette]\n\"my glass\" = \"#ffffff14\"\n").unwrap();
    assert!(file.palette.extra.contains_key("my glass"));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].key, "[palette] my glass");
    assert!(matches!(notes[0].kind, NoteKind::Unused { .. }));
}

#[test]
fn a_reference_is_the_name_it_holds_and_the_value_it_draws() {
    // Two models that name the same entry and draw the same colour are the same model, whether
    // a fill put the value in or it was built with it. The writer's parse-back check compares
    // the model it wrote with the one it reads back (write.rs), and a model the creator built
    // must not look different from the file's because of what a fill recorded in it.
    let src = "[palette]\naccent = \"#4c8dff\"\n[[games.elements]]\ntype = \"rect\"\nid = \"r\"\ncolor = \"@accent\"\n";
    let loaded = ThemeFile::parse(src).unwrap();
    let mut built = loaded.clone();
    let Element::Rect { color, .. } = &mut built.games.elements[0] else { panic!("not a rect") };
    let mut by_hand = crate::theme::Ref::named("accent", None);
    by_hand.set(Color::parse("#4c8dff").unwrap());
    *color = crate::theme::Brush::Solid(by_hand);
    assert_eq!(built, loaded);
    // And the name is part of it: the same colour typed out, the same colour named by another
    // entry or at another transparency is another model, or a writer that dropped the names
    // would pass its own check.
    let accent = Color::parse("#4c8dff").unwrap();
    let named = |name: &str, alpha: Option<u8>, value: Color| {
        let mut r = crate::theme::Ref::named(name, alpha);
        r.set(value);
        r
    };
    assert_ne!(named("accent", None, accent), crate::theme::Ref::new(accent));
    assert_ne!(named("accent", None, accent), named("selection", None, accent));
    assert_ne!(named("accent", Some(0xff), accent), named("accent", None, accent));
    let mut plain = loaded.clone();
    let Element::Rect { color, .. } = &mut plain.games.elements[0] else { panic!("not a rect") };
    *color = crate::theme::Brush::solid(accent);
    assert_ne!(plain, loaded);
}

#[test]
fn a_border_that_names_a_palette_number_is_written_even_where_zero_is_left_out() {
    // A key left out of a file when it is zero (a stack's `border_width`) must still be
    // written when it names an entry: the entry may hold 0 today and something else tomorrow.
    let src = "[palette]\nzero = 0\n[[games.elements]]\ntype = \"stack\"\nid = \"s\"\nborder_width = \"@zero\"\n";
    let (file, notes) = ThemeFile::load(src).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let text = file.to_theme_toml(None).unwrap();
    assert!(text.contains("border_width = \"@zero\""), "{text}");
    assert_eq!(ThemeFile::parse(&text).unwrap(), file);
    // Without a name it is left out, as it was before.
    let plain = ThemeFile::parse("[[games.elements]]\ntype = \"stack\"\nid = \"s\"\nborder_width = 0\n").unwrap();
    assert!(!plain.to_theme_toml(None).unwrap().contains("border_width"));
}

#[test]
fn a_reference_is_written_back_as_the_name_it_was_read_as() {
    let src = format!(
        "{PALETTE}[[games.elements]]\ntype = \"text\"\nid = \"t\"\n\
         style = {{ color = \"@accent/40\" }}\nbackground = \"@glass\"\n\
         [[games.elements]]\ntype = \"rect\"\nid = \"r\"\ncolor = {{ stops = [[\"@accent\", 0.0], [\"#000000\", 1.0]] }}\n"
    );
    let file = ThemeFile::parse(&src).unwrap();
    let text = file.to_theme_toml(None).unwrap();
    assert!(text.contains("color = \"@accent/40\""), "{text}");
    assert!(text.contains("background = \"@glass\""), "{text}");
    assert!(text.contains("[\"@accent\", 0.0]"), "{text}");
    // The writer's safety nets: the tidy form reads back as the same model, references and all.
    assert_eq!(ThemeFile::parse(&text).unwrap(), file);
    let raw = crate::theme::model::load::read_table(&src).unwrap();
    assert_eq!(ThemeFile::parse(&file.to_theme_toml(Some(&raw)).unwrap()).unwrap(), file);
}

#[test]
fn a_transparency_after_a_name_is_two_hex_digits() {
    for bad in ["+f", "-1", "f", "fff", "zz"] {
        let (file, notes) =
            load(&format!("[[games.elements]]\ntype = \"rect\"\nid = \"r\"\ncolor = \"@accent/{bad}\"\n"));
        assert!(matches!(&notes[..], [n] if matches!(n.kind, NoteKind::Unread { .. })), "{bad}: {notes:?}");
        // Kept as it was written, and drawn as the default.
        assert!(file.to_theme_toml(None).unwrap().contains(&format!("\"@accent/{bad}\"")), "{bad}");
    }
    let (_, notes) = load("[[games.elements]]\ntype = \"rect\"\nid = \"r\"\ncolor = \"@accent/0F\"\n");
    assert!(notes.is_empty(), "{notes:?}");
}

/// Every colour key of the format, as one `"@probe"` reference each, and the keys that look
/// like references but are text. The expected list is written out by hand (not read from the
/// walk under test).
#[test]
fn every_colour_key_is_a_reference_field_and_no_text_key_is() {
    let src = "
[palette]
probe = '#010203'
[collections]
background = '@probe'
[[collections.elements]]
type = 'image'
id = 'i'
path = '@probe'
visible_if = '@probe'
tint = '@probe'
overlay = '@probe'
shadow = '@probe'
fallback_text = '@probe'
fallback_style = { color = '@probe', shadow = { color = '@probe' } }
item_background = '@probe'
caption_background = '@probe'
uninstalled_scrim = '@probe'
selected_glow = { color = '@probe' }
[[collections.elements]]
type = 'text'
id = 't'
text = '@probe'
style = { color = '@probe' }
background = '@probe'
[[collections.elements]]
type = 'rect'
id = 'r'
color = '@probe'
border_color = '@probe'
track = '@probe'
fill = '@probe'
shadow = '@probe'
[[collections.elements]]
type = 'carousel'
id = 'c'
item_text_style = { color = '@probe' }
background = '@probe'
selected_border = '@probe'
item_tint = '@probe'
[[collections.elements]]
type = 'grid'
id = 'g'
item_text_style = { color = '@probe' }
selected_border = '@probe'
tiles = { background_color = '@probe', selector_color = '@probe', image_color = '@probe', selected_image_color = '@probe', selected_text_color = '@probe', selected_text_background = '@probe' }
[[collections.elements]]
type = 'textlist'
id = 'l'
style = { color = '@probe' }
selected_color = '@probe'
selector_color = '@probe'
favorite_color = '@probe'
selected_background = '@probe'
[[collections.elements]]
type = 'rating'
id = 'v'
color = '@probe'
value = '@probe'
[[collections.elements]]
type = 'datetime'
id = 'd'
style = { color = '@probe' }
background = '@probe'
format = '@probe'
[[collections.elements]]
type = 'rail'
id = 'n'
style = { color = '@probe' }
current_color = '@probe'
selector_color = '@probe'
background = '@probe'
[[collections.elements]]
type = 'rows'
id = 'w'
title_style = { color = '@probe' }
item_text_style = { color = '@probe' }
selected_border = '@probe'
[[collections.elements]]
type = 'badges'
id = 'b'
color = '@probe'
[[collections.elements]]
type = 'stack'
id = 's'
background = '@probe'
border_color = '@probe'
shadow = '@probe'
[[collections.elements.children]]
type = 'text'
id = 'k'
style = { color = '@probe' }
[[collections.elements]]
type = 'helpbar'
id = 'h'
style = { color = '@probe' }
icon_color = '@probe'
background = '@probe'
[desktop]
background_dim_color = '@probe'
background_image_masks = [{ stops = [['@probe', 0.0], ['@probe', 1.0]] }]
background_image_layers = ['@probe']
tile_fill = '@probe'
caption_fill = '@probe'
list_fill = '@probe'
card_fill = '@probe'
card_border = { color = '@probe', width = 1 }
rows = { selected_fill = '@probe', selected_bar = { color = '@probe', width = 2 }, selected_text = '@probe', text = '@probe', text_uninstalled = '@probe' }
selection_border = { color = '@probe', width = 2 }
window_gradient = '@probe'
sidebar_fill = '@probe'
topbar_fill = '@probe'
details_fill = '@probe'
[desktop.frame]
separators = { color = '@probe', width = 1 }
inset = { border_color = '@probe' }
[desktop.controls.play]
normal = { fill = '@probe', text = '@probe', border = '@probe' }
hover = { fill = '@probe' }
thumb = '@probe'
thumb_hover = '@probe'
track = '@probe'
[[desktop.views.topbar.elements]]
type = 'box'
id = 'x'
background = '@probe'
border_color = '@probe'
shadow = '@probe'
";
    let (file, notes) = ThemeFile::load(src).expect("loads");
    // Every name is in the palette, so nothing is unknown (the `shadow` notes are D4's).
    assert!(
        !notes.iter().any(|n| matches!(n.kind, NoteKind::UnknownName { .. } | NoteKind::OtherKind { .. })),
        "{notes:?}"
    );
    let mut found: Vec<String> = file.references().into_iter().map(|(key, name)| format!("{key} = {name}")).collect();
    found.sort();
    let want = [
        "[collections] b.color = probe",
        "[collections] background = probe",
        "[collections] c.background = probe",
        "[collections] c.item_text_style.color = probe",
        "[collections] c.item_tint = probe",
        "[collections] c.selected_border = probe",
        "[collections] d.background = probe",
        "[collections] d.style.color = probe",
        "[collections] g.item_text_style.color = probe",
        "[collections] g.selected_border = probe",
        "[collections] g.tiles.background_color = probe",
        "[collections] g.tiles.image_color = probe",
        "[collections] g.tiles.selected_image_color = probe",
        "[collections] g.tiles.selected_text_background = probe",
        "[collections] g.tiles.selected_text_color = probe",
        "[collections] g.tiles.selector_color = probe",
        "[collections] h.background = probe",
        "[collections] h.icon_color = probe",
        "[collections] h.style.color = probe",
        "[collections] i.caption_background = probe",
        "[collections] i.fallback_style.color = probe",
        "[collections] i.fallback_style.shadow.color = probe",
        "[collections] i.item_background = probe",
        "[collections] i.overlay = probe",
        "[collections] i.selected_glow.color = probe",
        "[collections] i.shadow.color = probe",
        "[collections] i.tint = probe",
        "[collections] i.uninstalled_scrim = probe",
        "[collections] l.favorite_color = probe",
        "[collections] l.selected_background = probe",
        "[collections] l.selected_color = probe",
        "[collections] l.selector_color = probe",
        "[collections] l.style.color = probe",
        "[collections] n.background = probe",
        "[collections] n.current_color = probe",
        "[collections] n.selector_color = probe",
        "[collections] n.style.color = probe",
        "[collections] r.border_color = probe",
        "[collections] r.color = probe",
        "[collections] r.shadow.color = probe",
        "[collections] r.track = probe",
        "[collections] s.background = probe",
        "[collections] s.border_color = probe",
        "[collections] s.shadow.color = probe",
        "[collections] s/k.style.color = probe",
        "[collections] t.background = probe",
        "[collections] t.style.color = probe",
        "[collections] v.color = probe",
        "[collections] w.item_text_style.color = probe",
        "[collections] w.selected_border = probe",
        "[collections] w.title_style.color = probe",
        "[desktop.controls.play] hover.fill = probe",
        "[desktop.controls.play] normal.border = probe",
        "[desktop.controls.play] normal.fill = probe",
        "[desktop.controls.play] normal.text = probe",
        "[desktop.controls.play] thumb = probe",
        "[desktop.controls.play] thumb_hover = probe",
        "[desktop.controls.play] track = probe",
        "[desktop.views.topbar] x.background = probe",
        "[desktop.views.topbar] x.border_color = probe",
        "[desktop.views.topbar] x.shadow.color = probe",
        "[desktop] background_dim_color = probe",
        "[desktop] background_image_layers[0] = probe",
        "[desktop] background_image_masks[0].stops[0] = probe",
        "[desktop] background_image_masks[0].stops[1] = probe",
        "[desktop] caption_fill = probe",
        "[desktop] card_border.color = probe",
        "[desktop] card_fill = probe",
        "[desktop] details_fill = probe",
        "[desktop] frame.inset.border_color = probe",
        "[desktop] frame.separators.color = probe",
        "[desktop] list_fill = probe",
        "[desktop] rows.selected_bar.color = probe",
        "[desktop] rows.selected_fill = probe",
        "[desktop] rows.selected_text = probe",
        "[desktop] rows.text = probe",
        "[desktop] rows.text_uninstalled = probe",
        "[desktop] selection_border.color = probe",
        "[desktop] sidebar_fill = probe",
        "[desktop] tile_fill = probe",
        "[desktop] topbar_fill = probe",
        "[desktop] window_gradient = probe",
    ];
    assert_eq!(found, want);
}

#[test]
fn a_size_takes_the_number_of_the_palette_entry_it_names() {
    let (file, notes) = load(
        "[[games.elements]]\ntype = \"stack\"\nid = \"s\"\ngap = \"@gap\"\npadding = \"@gap\"\n\
         [[games.elements]]\ntype = \"text\"\nid = \"t\"\nstyle = { letter_spacing = \"@nope\" }\n",
    );
    let Element::Stack { gap, common, .. } = &file.games.elements[0] else { panic!("not a stack") };
    assert_eq!(gap.get(), 12.0);
    // One value stands for all four sides, the name with it.
    let padding = common.padding.as_ref().expect("padding");
    assert_eq!(padding.to_array(), [12.0; 4]);
    assert_eq!(padding.bottom.name(), Some("gap"));
    // A number naming an entry the theme hasn't got keeps nothing, and is named.
    let Element::Text { style, .. } = &file.games.elements[1] else { panic!("not a text") };
    assert_eq!(style.letter_spacing.get(), 0.0);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].key, "[games] t.style.letter_spacing");
    // A colour's name is no use to a number, and the other way round.
    let (_, notes) = load(
        "[[games.elements]]\ntype = \"stack\"\nid = \"s\"\ngap = \"@accent\"\n\
         [[games.elements]]\ntype = \"rect\"\nid = \"r\"\ncolor = \"@gap\"\nopacity = \"@nope\"\n",
    );
    assert_eq!(
        notes.iter().map(|n| n.kind.clone()).collect::<Vec<_>>(),
        [
            NoteKind::OtherKind { name: "accent".into(), wants: Wants::Number },
            NoteKind::UnknownName { name: "nope".into(), wants: Wants::Number },
            NoteKind::OtherKind { name: "gap".into(), wants: Wants::Colour },
        ],
        "{notes:?}"
    );
}

#[test]
fn a_shorthand_naming_an_entry_the_theme_hasnt_got_is_one_note() {
    let (_, notes) = load(
        "[[games.elements]]\ntype = \"rect\"\nid = \"r\"\npadding = \"@nope\"\ncorner_radius = \"@nope\"\n\
         margin = [\"@a\", \"@b\", \"@a\", \"@a\"]\nborder_width = [\"@x\", 0, \"@x\", 0]\n",
    );
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    // Written once for all four sides or corners: one note for the key. Each side of its own:
    // a note for each side that names the entry, so none is said of a side that doesn't.
    assert_eq!(
        keys,
        [
            "[games] r.padding",
            "[games] r.margin.left",
            "[games] r.margin.top",
            "[games] r.margin.right",
            "[games] r.margin.bottom",
            "[games] r.corner_radius",
            "[games] r.border_width.left",
            "[games] r.border_width.right"
        ],
        "{notes:?}"
    );
    assert!(matches!(&notes[0].kind, NoteKind::UnknownName { name, .. } if name == "nope"));
}

#[test]
fn a_palette_number_a_key_cant_draw_is_held_to_the_keys_range_and_named() {
    let src = "[palette]\nhuge = 50\n[[games.elements]]\ntype = \"text\"\nid = \"t\"\n\
               style = { font_size = \"@huge\" }\n";
    let (file, notes) = ThemeFile::load(src).unwrap();
    let Element::Text { style, .. } = &file.games.elements[0] else { panic!("not a text") };
    assert_eq!(style.font_size.get(), crate::theme::model::limits::FONT_SIZE.screen.max);
    // The name stays, so the file is written back as it was and follows the entry again.
    assert_eq!(style.font_size.name(), Some("huge"));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].key, "[games] t.style.font_size");
    assert!(
        matches!(&notes[0].kind, NoteKind::Clamped { value, range, entry }
            if *value == 50.0 && *range == crate::theme::model::limits::FONT_SIZE.screen && entry.as_deref() == Some("huge")),
        "{notes:?}"
    );
    // The same entry in a desktop part is a size in points, where 50 is within the range.
    let desk = "[palette]\nhuge = 50\n[[desktop.views.topbar.elements]]\ntype = \"text\"\nid = \"t\"\n\
                style = { font_size = \"@huge\" }\n";
    let (file, notes) = ThemeFile::load(desk).unwrap();
    let el = &file.desktop.views.get(crate::theme::DeskPart::Topbar).expect("topbar").elements[0];
    assert_eq!(el.text_styles()[0].1.font_size.get(), 50.0);
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn a_palette_number_that_isnt_a_number_lodestar_can_draw_is_left_out_and_named() {
    let (file, notes) = ThemeFile::load("[palette]\nbad = nan\ngap = 12\n").unwrap();
    assert!(!file.palette.extra.contains_key("bad"));
    assert_eq!(file.palette.extra.get("gap"), Some(&PaletteValue::Number(12.0)));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].key, "palette.bad");
    assert_eq!(notes[0].kind, NoteKind::NotFinite);
}

/// Every number-or-reference key of §1.7, as one `"@probe"` each, and the numbers that are not
/// references (counts, places, sizes). The expected list is written out by hand.
#[test]
fn every_size_and_spacing_is_a_reference_field_and_no_count_or_place_is() {
    let src = "
[palette]
probe = 7
[[games.elements]]
type = 'rect'
id = 'r'
pos = ['@probe', '@probe']
size = ['@probe', '@probe']
origin = ['@probe', '@probe']
z = '@probe'
opacity = '@probe'
blur = '@probe'
padding = ['@probe', '@probe', '@probe', '@probe']
margin = '@probe'
corner_radius = '@probe'
border_width = '@probe'
selected_border_width = '@probe'
selected_radius = '@probe'
selected_glow = { color = '#ffffff', blur = '@probe' }
min = ['@probe', '@probe']
max = ['@probe', '@probe']
shadow = { color = '#000000', blur = '@probe', spread = '@probe', offset = ['@probe', '@probe'] }
[[games.elements]]
type = 'text'
id = 't'
max_lines = '@probe'
style = { font_size = '@probe', line_spacing = '@probe', letter_spacing = '@probe' }
[[games.elements]]
type = 'stack'
id = 's'
gap = '@probe'
max_width = '@probe'
border_width = '@probe'
[[games.elements]]
type = 'grid'
id = 'g'
spacing = '@probe'
columns = '@probe'
item_aspect = '@probe'
selected_scale = '@probe'
tiles = { corner_radius = '@probe' }
[[games.elements]]
type = 'carousel'
id = 'c'
item_size = ['@probe', '@probe']
visible_items = '@probe'
[[games.elements]]
type = 'rows'
id = 'w'
spacing = '@probe'
row_spacing = '@probe'
item_size = ['@probe', '@probe']
[[games.elements]]
type = 'textlist'
id = 'l'
item_padding = '@probe'
selector_width = '@probe'
selector_offset = '@probe'
row_height = '@probe'
[[games.elements]]
type = 'badges'
id = 'b'
badge_gap = ['@probe', '@probe']
lines = '@probe'
[[games.elements]]
type = 'helpbar'
id = 'h'
entry_spacing = '@probe'
label_spacing = '@probe'
[desktop]
rows = { corner_radius = '@probe' }
[desktop.frame]
inset = { margin = '@probe', corner_radius = '@probe' }
[desktop.controls.button]
padding = '@probe'
corner_radius = '@probe'
[[desktop.views.topbar.elements]]
type = 'box'
id = 'x'
gap = '@probe'
border_width = '@probe'
width = '@probe'
";
    let (file, notes) = ThemeFile::load(src).expect("loads");
    let mut found: Vec<String> = file.references().into_iter().map(|(key, name)| format!("{key} = {name}")).collect();
    found.sort();
    let want = [
        "[desktop.controls.button] corner_radius.bottom_left = probe",
        "[desktop.controls.button] corner_radius.bottom_right = probe",
        "[desktop.controls.button] corner_radius.top_left = probe",
        "[desktop.controls.button] corner_radius.top_right = probe",
        "[desktop.controls.button] padding.bottom = probe",
        "[desktop.controls.button] padding.left = probe",
        "[desktop.controls.button] padding.right = probe",
        "[desktop.controls.button] padding.top = probe",
        "[desktop.views.topbar] x.border_width.bottom = probe",
        "[desktop.views.topbar] x.border_width.left = probe",
        "[desktop.views.topbar] x.border_width.right = probe",
        "[desktop.views.topbar] x.border_width.top = probe",
        "[desktop.views.topbar] x.gap = probe",
        "[desktop] frame.inset.corner_radius.bottom_left = probe",
        "[desktop] frame.inset.corner_radius.bottom_right = probe",
        "[desktop] frame.inset.corner_radius.top_left = probe",
        "[desktop] frame.inset.corner_radius.top_right = probe",
        "[desktop] frame.inset.margin.bottom = probe",
        "[desktop] frame.inset.margin.left = probe",
        "[desktop] frame.inset.margin.right = probe",
        "[desktop] frame.inset.margin.top = probe",
        "[desktop] rows.corner_radius.bottom_left = probe",
        "[desktop] rows.corner_radius.bottom_right = probe",
        "[desktop] rows.corner_radius.top_left = probe",
        "[desktop] rows.corner_radius.top_right = probe",
        "[games] b.badge_gap.0 = probe",
        "[games] b.badge_gap.1 = probe",
        "[games] g.spacing = probe",
        "[games] g.tiles.corner_radius.bottom_left = probe",
        "[games] g.tiles.corner_radius.bottom_right = probe",
        "[games] g.tiles.corner_radius.top_left = probe",
        "[games] g.tiles.corner_radius.top_right = probe",
        "[games] h.entry_spacing = probe",
        "[games] h.label_spacing = probe",
        "[games] l.item_padding = probe",
        "[games] l.selector_offset = probe",
        "[games] l.selector_width = probe",
        "[games] r.blur = probe",
        "[games] r.border_width.bottom = probe",
        "[games] r.border_width.left = probe",
        "[games] r.border_width.right = probe",
        "[games] r.border_width.top = probe",
        "[games] r.corner_radius.bottom_left = probe",
        "[games] r.corner_radius.bottom_right = probe",
        "[games] r.corner_radius.top_left = probe",
        "[games] r.corner_radius.top_right = probe",
        "[games] r.margin.bottom = probe",
        "[games] r.margin.left = probe",
        "[games] r.margin.right = probe",
        "[games] r.margin.top = probe",
        "[games] r.max.0 = probe",
        "[games] r.max.1 = probe",
        "[games] r.min.0 = probe",
        "[games] r.min.1 = probe",
        "[games] r.opacity = probe",
        "[games] r.padding.bottom = probe",
        "[games] r.padding.left = probe",
        "[games] r.padding.right = probe",
        "[games] r.padding.top = probe",
        "[games] r.selected_border_width = probe",
        "[games] r.selected_glow.blur = probe",
        "[games] r.selected_radius = probe",
        "[games] r.shadow.blur = probe",
        "[games] r.shadow.offset.0 = probe",
        "[games] r.shadow.offset.1 = probe",
        "[games] r.shadow.spread = probe",
        "[games] s.border_width.bottom = probe",
        "[games] s.border_width.left = probe",
        "[games] s.border_width.right = probe",
        "[games] s.border_width.top = probe",
        "[games] s.gap = probe",
        "[games] s.max_width = probe",
        "[games] t.style.font_size = probe",
        "[games] t.style.letter_spacing = probe",
        "[games] t.style.line_spacing = probe",
        "[games] w.row_spacing = probe",
        "[games] w.spacing = probe",
    ];
    assert_eq!(found, want);
    // Listed is filled: the walk that lists a key is the one that puts the entry's value in.
    let button = &file.desktop.controls.looks["button"];
    assert_eq!(button.corner_radius.as_ref().map(|c| c.top_left.get()), Some(7.0));
    assert_eq!(button.padding.as_ref().map(|p| p.bottom.get()), Some(7.0));
    // A place, a count or a size that holds a name is a value that can't be read: the key
    // keeps its default and the file keeps the text (§14.2), as for any wrongly typed value.
    let mut unread: Vec<&str> =
        notes.iter().filter(|n| matches!(n.kind, NoteKind::Unread { .. })).map(|n| n.key.as_str()).collect();
    unread.sort();
    assert_eq!(
        unread,
        [
            "[games] b.lines",
            "[games] c.item_size",
            "[games] c.visible_items",
            "[games] g.columns",
            "[games] g.item_aspect",
            "[games] g.selected_scale",
            "[games] l.row_height",
            "[games] r.origin",
            "[games] r.pos",
            "[games] r.size",
            "[games] r.z",
            "[games] t.max_lines",
            "[games] w.item_size",
        ]
    );
    // A box's own size is the one key whose name lives in its word form ("auto", "*", "@gap"),
    // which the box layout resolves when it is built: it is a string, not a `Ref`.
    let topbar = file.desktop.views.get(crate::theme::DeskPart::Topbar).expect("topbar");
    assert_eq!(topbar.elements[0].common().width, Some(crate::theme::Length::Word("@probe".into())));
}

#[test]
fn past_the_notes_a_list_keeps_a_fill_counts_the_rest_without_making_them() {
    use crate::theme::model::limits::NOTES;
    // Each element names entries the palette hasn't got in a colour, in a shorthand of one
    // value and in each side of another (six notes), and a palette number past its range.
    let theme = |palette: &str| {
        let mut s = format!("[palette]\nhuge = 1000\n{palette}");
        for i in 0..NOTES {
            s.push_str(&format!(
                "[[games.elements]]\ntype = \"text\"\nid = \"t{i}\"\npadding = \"@nn\"\n\
                 margin = [\"@a\", \"@b\", \"@a\", \"@b\"]\nstyle = {{ color = \"@nc\", font_size = \"@huge\" }}\n"
            ));
        }
        ThemeFile::load(&s).expect("loads").0
    };
    let fill = |mut file: ThemeFile| crate::test_support::allocations(|| crate::theme::fill::load(&mut file));
    let (notes, missing) = fill(theme(""));
    let (none, found) = fill(theme("nc = \"#ffffff\"\nnn = 1\na = 1\nb = 1\n"));
    assert_eq!(crate::theme::model::notes::count(&notes), 7 * NOTES);
    // The names keep their first NOTES and count the rest; the numbers held are a list of their own.
    assert_eq!(notes.len(), NOTES + 1 + NOTES);
    assert_eq!(crate::theme::model::notes::count(&none), NOTES, "the font size is still past its range");
    // What the names the palette hasn't got cost is the notes kept, not the ones counted.
    assert!(missing < found + 3 * NOTES, "{missing} allocations against {found}");
}

#[test]
fn a_reference_that_cant_be_read_says_what_is_wrong_with_it() {
    let (_, notes) = load(
        "[[games.elements]]\ntype = \"rect\"\nid = \"r\"\ncolor = \"@accent/+f\"\n\
         border_color = \"@my glass\"\nopacity = \"@gap/80\"\ntrack = \"red\"\n",
    );
    let reasons: Vec<(&str, &str)> = notes
        .iter()
        .filter_map(|n| match &n.kind {
            NoteKind::Unread { reason } => Some((n.key.as_str(), reason.as_str())),
            _ => None,
        })
        .collect();
    let says = |key: &str, words: &str| reasons.iter().any(|(k, r)| *k == key && r.contains(words));
    // A colour or a gradient, and any other key that takes a reference: what the name or the
    // value got wrong, never serde's words for an enum.
    assert!(says("[games] r.color", "needs two hex digits after the “/”"), "{reasons:?}");
    assert!(says("[games] r.border_color", "isn't a palette entry's name"), "{reasons:?}");
    assert!(says("[games] r.opacity", "only a colour takes a transparency"), "{reasons:?}");
    assert!(says("[games] r.track", "red"), "{reasons:?}");
    assert!(reasons.iter().all(|(_, r)| !r.contains("variant")), "{reasons:?}");
}

#[test]
fn a_reference_in_four_sides_says_what_is_wrong_with_it() {
    let (_, notes) = load(
        "[[games.elements]]\ntype = \"stack\"\nid = \"s\"\npadding = [\"@x/80\", 0, 0, 0]\n\
         corner_radius = \"@r/80\"\nborder_width = \"wide\"\n\
         [[games.elements]]\ntype = \"stack\"\nid = \"t\"\npadding = [0, \"@my gap\", 0, 0]\n",
    );
    let reason = |key: &str| {
        notes.iter().find(|n| n.key == key).and_then(|n| match &n.kind {
            NoteKind::Unread { reason } => Some(reason.as_str()),
            _ => None,
        })
    };
    let says = |key: &str, words: &str| reason(key).is_some_and(|r| r.contains(words));
    assert!(says("[games] s.padding", "only a colour takes a transparency"), "{notes:?}");
    assert!(says("[games] s.corner_radius", "only a colour takes a transparency"), "{notes:?}");
    assert!(says("[games] s.border_width", "a number, a palette name or [left, top, right, bottom]"), "{notes:?}");
    assert!(says("[games] t.padding", "isn't a palette entry's name"), "{notes:?}");
}
